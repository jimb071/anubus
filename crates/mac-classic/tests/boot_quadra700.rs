//! Bring-up checks of the Quadra 700 machine against the real ROM (1 MB,
//! checksum 420DBFF3). Skipped when the ROM is absent and in debug builds.
//!
//! The ROM identifies the machine as a Quadra 700, tests the RAM, switches the
//! 68040 MMU on, plays the chime, scans the SCSI bus, boots System 7.0.1 from
//! the disk at ID 0 and the Finder draws its desktop on the DAFB frame
//! buffer (`Quadra700::color_frame`).

use mac_classic::quadra700::Quadra700;
use mac_classic::Guest68k;
use mac_core::Machine;

fn rom() -> Option<Vec<u8>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    mac_core::fixtures::read_any(&[
        root.join("roms/68040/Quadra700-900_420DBFF3.rom"),
        root.join("roms/Quadra700_420DBFF3.rom"),
    ])
    .filter(|r| r.len() == 0x10_0000)
}

#[test]
fn the_quadra_700_rom_identifies_the_machine_and_runs_its_start_up_code() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = Quadra700::new(rom, 8 << 20);
    assert!(m.cpu.is_040() && m.cpu.fpu.present, "a 68040 with its FPU");
    m.bus.io_log_limit = 300_000;
    for _ in 0..420 {
        m.step_frame();
    }
    // The ROM left the overlaid reset code for the real ROM image (which also
    // took the overlay off: RAM is at $0 now).
    assert!(
        (0x4080_0000..0x4090_0000).contains(&m.cpu.pc),
        "pc {:08X}",
        m.cpu.pc
    );
    assert!(!m.bus.overlay());
    // It identified the machine as a Quadra 700: its SCSI start-up code
    // programmed the DAFB SCSI control register ($24) and the 53C96 got commands.
    assert!(
        m.bus.dafb.log.iter().any(|(off, _, w)| *off == 0x24 && *w),
        "DAFB log {:X?}",
        m.bus.dafb.log
    );
    assert!(m.bus.esp.commands >= 1, "the ROM reset the SCSI chip");
    // The enhanced ASC answered ($B0) and the start-up chime was played through its FIFOs.
    assert!(m
        .bus
        .io_log
        .iter()
        .any(|(_, a, v, w)| !*w && *a == 0x50F1_4800 && *v == 0xB0));
    assert!(m.bus.asc.samples > 50_000, "{} samples", m.bus.asc.samples);
    // The 68040 MMU is on.
    assert!(m.cpu.mmu.m040 && m.cpu.mmu.active);
    assert!(!m.cpu.halted);
}

#[test]
fn a_quadra_700_can_be_built_and_reset_without_a_rom_that_runs() {
    // A blank 1 MB ROM: the machine constructs, resets (vectors from the
    // ROM image shown at $0) and executes a few instructions without
    // panicking.
    let mut rom = vec![0u8; 0x10_0000];
    rom[0..4].copy_from_slice(&0x0000_2000u32.to_be_bytes()); // SSP
    rom[4..8].copy_from_slice(&0x0000_0100u32.to_be_bytes()); // PC
    rom[0x100..0x102].copy_from_slice(&0x4E71u16.to_be_bytes()); // NOP
    let mut m = Quadra700::new(rom, 4 << 20);
    assert_eq!((m.cpu.pc, m.cpu.a[7]), (0x100, 0x2000));
    m.step();
    assert_eq!(m.cpu.pc, 0x102);
    assert!(m.bus.overlay());
}

/// The name of the running application (low memory CurApName, $910).
fn app_name(m: &mut Quadra700) -> String {
    use mac_cpu_68k::Bus;
    let n = usize::from(m.bus.read8(0x910));
    (0..n.min(31))
        .map(|i| char::from(m.bus.read8(0x911 + i as u32)))
        .collect()
}

#[test]
fn system_7_0_1_boots_from_scsi_to_a_rendered_finder_desktop_on_the_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = Quadra700::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    let mut frames = 0;
    while app_name(&mut m) != "Finder" && frames < 4000 {
        m.step_frame();
        frames += 1;
    }
    assert_eq!(
        app_name(&mut m),
        "Finder",
        "no Finder after {frames} frames"
    );
    // Let the Finder draw its windows.
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(
        m.bus.scsi.blocks_read > 1000,
        "{} blocks",
        m.bus.scsi.blocks_read
    );
    // The 60 Hz tick runs (VIA2 timer 1 on PB7 into VIA1 CA1).
    let ticks = {
        use mac_cpu_68k::Bus;
        m.bus.read32(0x16A)
    };
    assert!(ticks > 100, "Ticks {ticks}");
    // A 640x480 picture from the DAFB with the Finder's black-and-white desktop.
    let f = m.color_frame().expect("a colour frame");
    assert_eq!((f.width, f.height), (640, 480));
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let black = px.iter().filter(|&&p| p & 0xFF_FFFF == 0).count();
    let white = px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF).count();
    assert!(
        black > 20_000 && white > 20_000 && black + white == px.len(),
        "{black} black, {white} white of {}",
        px.len()
    );
    // The menu bar is white with black text; the very top row is not the dithered desktop.
    let top_white = px[..640]
        .iter()
        .filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF)
        .count();
    assert!(
        top_white > 400,
        "menu bar: {top_white} white pixels in row 0"
    );
}

/// Boot with one extra SCSI target (`second_disk` at ID 1, or a CD-ROM at ID 3)
/// and return the names of the mounted volumes.
fn boot_with_extra_target(cd: bool) -> Option<(Quadra700, Vec<String>)> {
    boot_with_targets(cd, !cd)
}

fn boot_with_targets(cd: bool, disk: bool) -> Option<(Quadra700, Vec<String>)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda), Ok(driver)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
        mac_core::fixtures::read(root.join("disks/apple_scsi_driver.bin")),
    ) else {
        return None;
    };
    let volume = |name: &str| {
        let bare = mac_core::hfs_write::build_empty_volume(name, 2 << 20, 0).unwrap();
        mac_core::hda::ensure_partitioned(&bare, Some(&driver)).unwrap()
    };
    let mut m = Quadra700::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    if cd {
        m.bus.scsi.attach_cdrom(3, volume("Disc"));
    }
    if disk {
        m.bus.scsi.attach_disk(1, volume("Second"));
    }
    for _ in 0..2600 {
        m.step_frame();
    }
    let vols = m.mounted_volumes().into_iter().map(|v| v.0).collect();
    Some((m, vols))
}

#[test]
fn a_second_scsi_disk_mounts_on_the_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some((mut m, vols)) = boot_with_extra_target(false) else {
        return;
    };
    assert!(vols.iter().any(|v| v == "Second"), "{vols:?}");
    assert!(m.finder_running());
}

#[test]
fn an_apple_partitioned_cd_rom_mounts_on_the_quadra_700_and_ejects() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some((mut m, vols)) = boot_with_extra_target(true) else {
        return;
    };
    assert!(vols.iter().any(|v| v == "Disc"), "{vols:?}");
    assert!(
        m.finder_running(),
        "the Finder survives the Desktop writes to the disc"
    );
    assert!(m.bus.scsi.cdrom_present(3));
    assert!(m.bus.scsi.eject_cdrom(3));
}

#[test]
fn a_second_disk_and_a_cd_rom_mount_together_on_the_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some((mut m, vols)) = boot_with_targets(true, true) else {
        return;
    };
    assert!(vols.iter().any(|v| v == "Second"), "{vols:?}");
    assert!(vols.iter().any(|v| v == "Disc"), "{vols:?}");
    assert!(m.finder_running());
    assert!(m.bus.scsi.eject_cdrom(3));
}

#[test]
fn the_quadra_700_boots_with_16_and_68_mb() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    for mb in [16usize, 68] {
        let mut m = Quadra700::new(rom.clone(), mb << 20);
        m.bus.scsi.attach_disk(0, hda.clone());
        let mut frames = 0;
        while app_name(&mut m) != "Finder" && frames < 4000 {
            m.step_frame();
            frames += 1;
        }
        assert_eq!(
            app_name(&mut m),
            "Finder",
            "{mb} MB: no Finder after {frames} frames"
        );
    }
}

#[test]
fn a_nubus_colour_card_in_slot_d_becomes_the_main_display_and_survives_a_save_state() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = Quadra700::new(rom.clone(), 8 << 20);
    assert!(
        !m.install_card("C", "color-video", 4096),
        "$C is not a Quadra slot"
    );
    assert!(
        !m.install_card("D", "ethernet", 4096),
        "only the video card exists"
    );
    assert!(m.install_card("D", "color-video", 4096));
    assert!(m.install_card("E", "color-video", 1024));
    m.bus.scsi.attach_disk(0, hda);
    let mut frames = 0;
    while app_name(&mut m) != "Finder" && frames < 4000 {
        m.step_frame();
        frames += 1;
    }
    assert_eq!(app_name(&mut m), "Finder");
    for _ in 0..300 {
        m.step_frame();
    }
    // The Slot Manager found the card's Declaration ROM and ran its 68k driver, and the
    // Finder drew its desktop in the card's video RAM.
    let (regs, vram) = {
        let v = m
            .bus
            .nubus
            .card(0xD)
            .and_then(|c| c.as_any().downcast_ref::<mac_devices::nubus::VideoCard>())
            .expect("the card");
        (v.reg_writes, v.vram_writes)
    };
    assert!(
        regs > 4 && vram > 50_000,
        "{regs} register and {vram} VRAM writes"
    );
    let picture = |m: &Quadra700| {
        let f = m.color_frame().expect("a picture");
        assert_eq!((f.width, f.height), (640, 480));
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        px
    };
    let before = picture(&m);
    let black = before.iter().filter(|&&p| p & 0xFF_FFFF == 0).count();
    let white = before
        .iter()
        .filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF)
        .count();
    assert!(
        black > 20_000 && white > 20_000,
        "{black} black, {white} white"
    );
    // The state holds the card (its video RAM, palette and mode).
    let state = m.save_state();
    let mut other = Quadra700::new(rom, 8 << 20);
    other
        .load_state(&state)
        .expect("loads into a machine without the cards");
    assert!(other.bus.nubus.card(0xD).is_some() && other.bus.nubus.card(0xE).is_some());
    assert_eq!(picture(&other), before, "the card's picture is back");
    assert_eq!(other.save_state(), state);
}

fn run(m: &mut Quadra700, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

fn names(m: &mut Quadra700) -> Vec<String> {
    m.mounted_volumes().into_iter().map(|v| v.0).collect()
}

#[test]
fn floppies_mount_eject_swap_and_save_on_the_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda), Ok(boot_floppy)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
        mac_core::fixtures::read(root.join("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = Quadra700::new(rom.clone(), 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    run(&mut m, 2600);
    assert!(m.finder_running());
    assert!(m.floppy_data(1).is_none());

    // Insert: the volume appears and its sectors are read through the driver.
    assert!(m.insert_floppy_now(1, boot_floppy.clone()));
    run(&mut m, 300);
    let v = names(&mut m);
    assert!(v.iter().any(|v| v == "System Tools"), "{v:?}");
    assert!(m.fd_io[0][0] >= 2, "sectors read: {:?}", m.fd_io);

    // A state saved with the disk in place restores it.
    let state = m.save_state();
    let mut r = Quadra700::new(rom, 8 << 20);
    r.load_state(&state).expect("state loads");
    assert_eq!(r.floppy_data(1).map(<[u8]>::len), Some(boot_floppy.len()));
    run(&mut r, 30);
    assert!(names(&mut r).iter().any(|v| v == "System Tools"));

    // Eject: the guest unmounts it, the media leaves, and it was written back.
    m.eject_floppy(1);
    run(&mut m, 300);
    assert!(m.floppy_data(1).is_none());
    let back = m.take_ejected(1).expect("the disk came out");
    assert_eq!(back.len(), boot_floppy.len());
    let v = names(&mut m);
    assert!(!v.iter().any(|v| v == "System Tools"), "{v:?}");

    // 400K, then swap to 800K, then a 1.44 MB disk, in the external drive too.
    let k400 = mac_core::hfs_write::build_empty_volume("Four", 400 * 1024, 0).unwrap();
    assert!(m.insert_floppy_now(1, k400));
    run(&mut m, 300);
    let v = names(&mut m);
    assert!(v.iter().any(|v| v == "Four"), "{v:?}");
    assert!(m.swap_floppy(1, boot_floppy.clone()));
    run(&mut m, 500);
    let v = names(&mut m);
    assert!(v.iter().any(|v| v == "System Tools"), "{v:?}");
    assert!(!v.iter().any(|v| v == "Four"), "{v:?}");
    let hd = mac_core::hfs_write::build_empty_volume("HD Disk", 1_474_560, 0).unwrap();
    assert!(m.insert_floppy_now(2, hd));
    run(&mut m, 300);
    let v = names(&mut m);
    assert!(v.iter().any(|v| v == "HD Disk"), "{v:?}");
    assert!(m.finder_running());
}

/// Run until the Finder is the current application (and a little longer).
fn to_finder(m: &mut Quadra700, what: &str) {
    let mut frames = 0;
    while app_name(m) != "Finder" && frames < 6000 {
        m.step_frame();
        frames += 1;
    }
    assert_eq!(
        app_name(m),
        "Finder",
        "{what}: no Finder after {frames} frames"
    );
    run(m, 200);
}

/// `BufPtr` ($10C), the top of usable memory as the OS sees it.
fn buf_ptr(m: &mut Quadra700) -> u32 {
    use mac_cpu_68k::Bus;
    m.bus.read32(0x10C)
}

/// The Memory control panel's 32-bit addressing switch is a flag in parameter
/// RAM that the start-up code reads. It used to be lost on every start: the
/// clock chip kept the traditional 20 PRAM bytes on top of the extended PRAM's
/// `NuMc` signature, so the ROM found its PRAM invalid each time and wrote the
/// defaults (24-bit addressing) over everything.
#[test]
fn the_32_bit_addressing_flag_survives_resets_and_restarts_on_the_quadra_700() {
    use mac_classic::quadra700::{PRAM_32BIT, PRAM_MM_FLAGS};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    // First start with the PRAM of a new machine: the ROM signs the extended
    // PRAM, and the traditional bytes it writes later leave the signature alone.
    let mut m = Quadra700::new(rom.clone(), 68 << 20);
    m.bus.scsi.attach_disk(0, hda.clone());
    to_finder(&mut m, "first start");
    assert_eq!(&m.pram()[0x0C..0x10], b"NuMc", "extended PRAM signature");
    assert!(mac_classic::pram_is_valid(m.pram()));
    assert!(!m.addressing_32bit(), "a new machine starts in 24-bit mode");
    let top24 = buf_ptr(&mut m);
    assert!(
        top24 < 0x0080_0000,
        "24-bit mode uses 8 MB: BufPtr {top24:08X}"
    );

    // Switch 32-bit addressing on the way the Memory control panel does: the
    // guest's own _ReadXPRam / _WriteXPRam through the clock chip.
    let mut flags = [0u8];
    assert_eq!(m.guest_xpram(false, 0x8A, &mut flags, 20_000_000), Some(0));
    assert_eq!(
        flags[0],
        m.pram()[PRAM_MM_FLAGS],
        "the guest reads the chip"
    );
    flags[0] |= PRAM_32BIT;
    assert_eq!(m.guest_xpram(true, 0x8A, &mut flags, 20_000_000), Some(0));
    assert_eq!(m.pram()[PRAM_MM_FLAGS] & PRAM_32BIT, PRAM_32BIT);
    let sysparam = m.pram()[0x10..0x20].to_vec();

    // A soft reset keeps the chip's contents, and the ROM accepts them.
    m.reset();
    m.bus.ram[0x910] = 0; // the old CurApName
    to_finder(&mut m, "after the reset");
    assert_eq!(&m.pram()[0x0C..0x10], b"NuMc");
    assert_eq!(m.pram()[PRAM_MM_FLAGS] & PRAM_32BIT, PRAM_32BIT);
    assert_eq!(
        m.pram()[0x10..0x20],
        sysparam[..],
        "the traditional bytes too"
    );
    assert!(m.addressing_32bit(), "MMU32Bit after the reset");
    // All 68 MB are in use now: memory above the 24-bit limit.
    let top32 = buf_ptr(&mut m);
    assert!(top32 > 0x0400_0000, "BufPtr {top32:08X}");
    assert!(m.bus.ram[0x0100_0000..].iter().any(|&b| b != 0));
    assert!(!m.cpu.halted);

    // A new emulator run that gets the saved PRAM back (what the desktop does
    // with its PRAM file) starts in 32-bit mode as well.
    // A disk is in the floppy drive this time: the ROM reads its boot blocks
    // through the `.Sony` driver while it runs at $408x_xxxx. (The driver
    // emulation used to finish such a request at the ROM's 24-bit alias,
    // which is RAM with 32-bit addressing: a sad Mac, 0000000F 00000004.)
    let saved = *m.pram();
    let mut m = Quadra700::new(rom, 68 << 20);
    m.set_pram(&saved);
    m.bus.scsi.attach_disk(0, hda);
    assert!(m.mount_floppy(vec![0; 800 * 1024], false));
    to_finder(&mut m, "new run");
    assert!(m.fd_io[0][0] >= 1, "floppy sectors read: {:?}", m.fd_io);
    assert!(m.addressing_32bit(), "MMU32Bit in the new run");
    assert!(buf_ptr(&mut m) > 0x0400_0000);
    assert_eq!(m.pram()[PRAM_MM_FLAGS] & PRAM_32BIT, PRAM_32BIT);
    // The Finder drew its desktop.
    let f = m.color_frame().expect("a colour frame");
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let white = px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF).count();
    assert!(white > 20_000 && white < px.len() - 20_000, "{white} white");

    // Switching it off again persists the same way.
    let mut flags = [saved[PRAM_MM_FLAGS] & !PRAM_32BIT];
    assert_eq!(m.guest_xpram(true, 0x8A, &mut flags, 20_000_000), Some(0));
    m.reset();
    m.bus.ram[0x910] = 0;
    to_finder(&mut m, "back in 24-bit mode");
    assert!(!m.addressing_32bit());
    assert!(buf_ptr(&mut m) < 0x0080_0000);
}

/// System 7.5.3 from the 2 GB sparse install disk, 68 MB, 32-bit addressing.
/// The disk is the user's own (`disks/Quadra_2047MB_ID1.hda`); the test works
/// on a copy and is skipped without it.
#[test]
fn system_7_5_3_boots_in_32_bit_mode_with_68_mb_on_the_quadra_700() {
    use mac_classic::quadra700::{PRAM_32BIT, PRAM_MM_FLAGS};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let disk = root.join("disks/Quadra_2047MB_ID1.hda");
    let (Some(rom), Ok(bytes)) = (rom(), mac_core::fixtures::read(&disk)) else {
        return;
    };
    if !bytes.starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("disks/Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    }
    let dir_scratch = mac_core::fixtures::ScratchDir::new("q700-753");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).expect("temp dir");
    let copy = dir.join("disk.hda");
    std::fs::write(&copy, &bytes).expect("copy the disk");
    let attach = |m: &mut Quadra700| {
        let img = mac_core::sparse::SparseImage::open(&copy).expect("sparse image");
        m.bus
            .scsi
            .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    };
    let mut m = Quadra700::new(rom.clone(), 68 << 20);
    attach(&mut m);
    to_finder(&mut m, "7.5.3, first start");
    assert!(!m.addressing_32bit());
    let mut pram = *m.pram();
    assert_eq!(&pram[0x0C..0x10], b"NuMc");
    pram[PRAM_MM_FLAGS] |= PRAM_32BIT;
    drop(m);

    let mut m = Quadra700::new(rom, 68 << 20);
    m.set_pram(&pram);
    attach(&mut m);
    to_finder(&mut m, "7.5.3 in 32-bit mode");
    run(&mut m, 600);
    assert!(m.addressing_32bit(), "MMU32Bit");
    assert_eq!(m.pram()[PRAM_MM_FLAGS] & PRAM_32BIT, PRAM_32BIT);
    assert!(buf_ptr(&mut m) > 0x0400_0000, "BufPtr above 64 MB");
    assert!(!m.cpu.halted && m.fault().is_none());
    assert_eq!(app_name(&mut m), "Finder");
    assert!(m.step_to_event_call(40_000_000), "the Finder is idle");
    drop(m);
    let _ = std::fs::remove_dir_all(&dir);
}

/// (MTemp, RawMouse) as (v, h) pairs from low memory.
fn mouse_lowmem(m: &mut Quadra700) -> ((i16, i16), (i16, i16)) {
    use mac_cpu_68k::Bus;
    let mut w = |a: u32| m.bus.read16(a) as i16;
    ((w(0x828), w(0x82A)), (w(0x82C), w(0x82E)))
}

/// Move the mouse and check that the cursor task took the new position.
fn assert_cursor_follows(m: &mut Quadra700, what: &str) {
    let (t0, _) = mouse_lowmem(m);
    for _ in 0..30 {
        m.mouse_move(5, 3);
        m.step_frame();
    }
    run(m, 30);
    let (t1, raw) = mouse_lowmem(m);
    assert!(
        t1.0 > t0.0 + 40 && t1.1 > t0.1 + 40,
        "{what}: MTemp did not move: {t0:?} -> {t1:?}"
    );
    assert_eq!(raw, t1, "{what}: the cursor task copies MTemp to RawMouse");
}

/// The cursor is moved by a VBL task of the main screen's slot. With the
/// screen on a NuBus card that is the card's slot interrupt: the card raises
/// it at each vertical blank and its driver's handler runs the slot's VBL
/// tasks. (The card used to raise nothing: the pointer stood still while
/// clicks, which come from ADB, still worked.)
#[test]
fn the_cursor_follows_the_mouse_on_the_built_in_screen_and_on_a_nubus_card() {
    use mac_classic::quadra700::{PRAM_32BIT, PRAM_MM_FLAGS};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    // The built-in DAFB screen.
    let mut m = Quadra700::new(rom.clone(), 8 << 20);
    m.bus.scsi.attach_disk(0, hda.clone());
    to_finder(&mut m, "built-in screen");
    assert_cursor_follows(&mut m, "built-in screen");
    let mut pram = *m.pram();

    // A card in slot D, with 24-bit and with 32-bit addressing.
    for bits32 in [false, true] {
        let what = if bits32 {
            "card, 32-bit"
        } else {
            "card, 24-bit"
        };
        if bits32 {
            pram[PRAM_MM_FLAGS] |= PRAM_32BIT;
        }
        let mut m = Quadra700::new(rom.clone(), 8 << 20);
        m.set_pram(&pram);
        assert!(m.install_card("D", "color-video", 4096));
        m.bus.scsi.attach_disk(0, hda.clone());
        to_finder(&mut m, what);
        assert_eq!(m.addressing_32bit(), bits32, "{what}");
        assert!(m.card_is_main);
        // QuickDraw's screen is the card, with its frame buffer at the start
        // of slot D's super slot space (all of the video RAM, so a frame of
        // more than 960 KB such as 640x480 in millions of colours fits).
        let (refnum, base, row_bytes, pixel_size) = m.main_screen();
        assert!(refnum < 0, "{what}: a driver owns the screen");
        assert_eq!(base, 0xD000_0000, "{what}: baseAddr");
        assert_eq!((row_bytes, pixel_size), (80, 1), "{what}");
        assert_cursor_follows(&mut m, what);
        // The interrupt is acknowledged soon after each vertical blank (a
        // frame ends with one): the line is not stuck.
        run(&mut m, 2);
        for _ in 0..50_000 {
            m.step();
        }
        assert_eq!(m.bus.nubus.irq_lines(), 0, "{what}: the handler cleared it");
        assert!(!m.cpu.halted);
    }
}

/// A video card with a 5120x1440 monitor (a 32:9 ultrawide): System 7.0.1
/// starts on it in both addressing modes, the Finder draws its desktop over
/// the whole width and the pointer follows the mouse.
#[test]
fn the_quadra_700_boots_on_a_5120x1440_video_card() {
    use mac_classic::quadra700::{PRAM_32BIT, PRAM_MM_FLAGS};
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let vram = mac_core::colorfb::native_vram_kb(5120, 1440) as usize;
    let mut pram = None;
    for bits32 in [false, true] {
        let what = if bits32 { "32-bit" } else { "24-bit" };
        let mut m = Quadra700::new(rom.clone(), 8 << 20);
        if let Some(p) = pram {
            m.set_pram(&p);
        }
        assert!(!m.install_card_sized("D", "color-video", vram, Some((6000, 1440))));
        assert!(m.install_card_sized("D", "color-video", vram, Some((5120, 1440))));
        assert_eq!(m.screen_size(), (5120, 1440));
        m.bus.scsi.attach_disk(0, hda.clone());
        to_finder(&mut m, what);
        assert_eq!(m.addressing_32bit(), bits32, "{what}");
        let (refnum, base, row_bytes, pixel_size) = m.main_screen();
        assert!(refnum < 0, "{what}");
        assert_eq!(
            (base, row_bytes, pixel_size),
            (0xD000_0000, 640, 1),
            "{what}"
        );
        let f = m.color_frame().expect("a colour frame");
        assert_eq!((f.width, f.height), (5120, 1440));
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        // The menu bar's white row reaches the right edge, and the desktop
        // pattern (black and white mixed) fills the far bottom-right corner.
        let white = |p: &u32| p & 0xFF_FFFF == 0xFF_FFFF;
        let top = px[5120 * 4..5120 * 5].iter().filter(|p| white(p)).count();
        assert!(top > 5000, "{what}: {top} white pixels in menu bar row 4");
        let corner: Vec<u32> = (1400..1440)
            .flat_map(|y| px[y * 5120 + 5000..y * 5120 + 5120].to_vec())
            .collect();
        let w = corner.iter().filter(|p| white(p)).count();
        assert!(
            w > corner.len() / 4 && w < corner.len() * 3 / 4,
            "{what}: {w} of {} white in the corner",
            corner.len()
        );
        assert_cursor_follows(&mut m, what);
        // A save state brings the big screen back.
        let state = m.save_state();
        let mut r = Quadra700::new(rom.clone(), 8 << 20);
        r.load_state(&state).expect("state");
        assert_eq!(r.screen_size(), (5120, 1440), "{what}");
        let mut p = *m.pram();
        p[PRAM_MM_FLAGS] |= PRAM_32BIT;
        pram = Some(p);
    }
}

/// The card's monitor settings: one video sResource per screen size, the one
/// in use listed first. Picking another through the driver's SetDefaultMode
/// (what Monitors > Options does) changes nothing at once; after a restart
/// the Mac comes up on the new size.
#[test]
fn a_monitor_setting_chosen_in_the_guest_is_the_screen_after_a_restart() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let video = |m: &Quadra700| -> (Vec<(u32, u32)>, Option<u8>, Option<u8>) {
        let (_, v) = m.bus.nubus.video_card().expect("a video card");
        (
            v.settings().to_vec(),
            v.sp_id_of((1024, 768)),
            v.sp_id_of((640, 480)),
        )
    };
    let mut m = Quadra700::new(rom, 8 << 20);
    assert!(m.install_card_sized("D", "color-video", 32 * 1024, Some((640, 480))));
    m.bus.scsi.attach_disk(0, hda);
    to_finder(&mut m, "640x480");
    let (settings, id_1024, id_640) = video(&m);
    assert!(settings.contains(&(5120, 1440)) && settings.len() >= 18);
    let id_640 = id_640.expect("a 640x480 setting");
    assert_eq!(m.screen_size(), (640, 480));
    assert_eq!(m.main_screen().2, 80);
    // One screen only: the other settings are listed, not opened.
    assert_eq!(m.bus.nubus.video_card().expect("a video card").1.opens, 1);
    assert_eq!(m.guest_video_default(None, 20_000_000), Some((0, id_640)));

    let id = id_1024.expect("a 1024x768 setting");
    assert_ne!(id, id_640);
    assert_eq!(m.guest_video_default(Some(id), 20_000_000), Some((0, id)));
    assert_eq!(m.card_selected_size(), Some((1024, 768)));
    assert_eq!(
        m.screen_size(),
        (640, 480),
        "nothing changes until the restart"
    );
    run(&mut m, 60);
    assert_eq!(app_name(&mut m), "Finder");

    m.reset();
    m.bus.ram[0x910] = 0;
    to_finder(&mut m, "1024x768 after the restart");
    assert_eq!(m.screen_size(), (1024, 768));
    let (refnum, base, row_bytes, pixel_size) = m.main_screen();
    assert!(refnum < 0);
    assert_eq!((base, row_bytes, pixel_size), (0xD000_0000, 128, 1));
    let (_, id_1024, same_640) = video(&m);
    assert_eq!(
        (id_1024, same_640),
        (Some(id), Some(id_640)),
        "the settings keep their spIDs"
    );
    assert_eq!(m.bus.nubus.video_card().expect("a video card").1.opens, 1);
    assert_eq!((m.pram()[0x80], m.pram()[0x81]), (0xD, id));
    assert_eq!(m.guest_video_default(None, 20_000_000), Some((0, id)));
    assert_cursor_follows(&mut m, "1024x768");
    // The Finder's desktop reaches the new bottom-right corner.
    let f = m.color_frame().expect("a colour frame");
    assert_eq!((f.width, f.height), (1024, 768));
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let white = (700..768)
        .flat_map(|y| px[y * 1024 + 900..y * 1024 + 1024].to_vec())
        .filter(|p| p & 0xFF_FFFF == 0xFF_FFFF)
        .count();
    assert!(white > 1000 && white < 68 * 124 - 1000, "{white} white");
}

/// The bytes of the card's visible frame.
fn card_frame(m: &Quadra700) -> Vec<u8> {
    let f = m.color_frame().expect("a colour frame");
    f.vram[..f.stride * f.height as usize].to_vec()
}

/// The video card's 2D engine against the Mac's own QuickDraw: two machines
/// that differ only in `accel` boot System 7.0.1 on an 800x600 card screen and
/// then paint, erase, pattern-fill and invert large rectangles (one of them
/// under the cursor) through the guest's QuickDraw traps. The video RAM has
/// to be byte for byte the same, at 256 colours and at millions, while the
/// accelerated machine needs a small fraction of the instructions.
#[test]
fn accelerated_rectangles_leave_the_same_video_ram_as_quickdraw() {
    use mac_classic::quadra700::RectOp;
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    // A first start signs the PRAM; slot D's record ($66) then gets the
    // depth to start in (mode $83 = 8 bits, $85 = 32 bits).
    let mut first = Quadra700::new(rom.clone(), 8 << 20);
    assert!(first.install_card_sized("D", "color-video", 8192, Some((800, 600))));
    first.bus.scsi.attach_disk(0, hda.clone());
    to_finder(&mut first, "first start");
    let pram = *first.pram();
    drop(first);

    let grey = [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55];
    let calls: [(RectOp, [i16; 4], [u8; 8]); 7] = [
        (RectOp::Erase, [40, 0, 600, 800], [0; 8]),
        (RectOp::Paint, [100, 50, 500, 700], [0; 8]),
        (RectOp::Fill, [0, 0, 300, 800], grey), // over the menu bar and the cursor
        (RectOp::Invert, [150, 100, 450, 650], [0; 8]),
        (
            RectOp::Fill,
            [200, 3, 333, 777],
            [0xFF, 0, 0xFF, 0, 0xFF, 0, 0xFF, 0],
        ),
        (RectOp::Erase, [-20, -20, 30, 30], [0; 8]), // clipped by the screen, under the cursor
        (RectOp::Paint, [590, 790, 700, 900], [0; 8]),
    ];
    for (mode, bits) in [(0x83u8, 8u16), (0x85, 32)] {
        let mut frames = Vec::new();
        let mut counts = Vec::new();
        let mut update_regions = Vec::new();
        let mut all_steps: Vec<Vec<(String, Vec<u8>)>> = Vec::new();
        for accel in [true, false] {
            let what = format!("{bits} bits, accel {accel}");
            let mut m = Quadra700::new(rom.clone(), 8 << 20);
            let mut p = pram;
            p[0x68] = mode;
            m.set_pram(&p);
            m.accel = accel;
            assert!(m.install_card_sized("D", "color-video", 8192, Some((800, 600))));
            m.bus.scsi.attach_disk(0, hda.clone());
            to_finder(&mut m, &what);
            run(&mut m, 240);
            assert_eq!(m.main_screen().3, bits, "{what}: the screen's depth");
            let after_boot = card_frame(&m);
            let mut n = 0u64;
            for (op, rect, pat) in calls {
                n += m
                    .guest_rect_call(op, rect, pat, 40_000_000)
                    .unwrap_or_else(|| panic!("{what}: {op:?} did not return"));
            }
            // Scrolls in the four directions (the second and fourth areas
            // have the cursor on them) and overlapping screen-to-screen
            // copies, one of them over the cursor.
            let mut regions = Vec::new();
            let mut steps: Vec<(String, Vec<u8>)> = Vec::new();
            for (rect, dh, dv) in [
                ([40i16, 0, 600, 800], 0i16, -16i16),
                ([0, 0, 600, 800], 0, 24),
                ([100, 50, 500, 700], -8, 0),
                ([0, 0, 300, 400], 37, 0),
                ([200, 200, 260, 300], 0, -500),
            ] {
                let (count, region) = m
                    .guest_scroll_call(rect, rect, dh, dv, 40_000_000)
                    .unwrap_or_else(|| panic!("{what}: ScrollRect did not return"));
                n += count;
                regions.push(region[..5].to_vec());
                steps.push((
                    format!("ScrollRect {rect:?} by ({dh},{dv})"),
                    card_frame(&m),
                ));
            }
            let whole = [0i16, 0, 600, 800];
            for (src, dst) in [
                ([100i16, 100, 400, 500], [121i16, 137, 421, 537]),
                ([150, 200, 450, 600], [90, 150, 390, 550]),
                ([0, 0, 200, 300], [10, 5, 210, 305]),
                ([300, 500, 700, 900], [250, 450, 650, 850]),
            ] {
                n += m
                    .guest_copy_call(src, dst, whole, 40_000_000)
                    .unwrap_or_else(|| panic!("{what}: CopyBits did not return"));
                steps.push((format!("CopyBits {src:?} to {dst:?}"), card_frame(&m)));
            }
            // Let the cursor and anything timed settle.
            run(&mut m, 240);
            assert_eq!(app_name(&mut m), "Finder", "{what}");
            assert!(!m.cpu.halted);
            if accel {
                assert_eq!(m.accel_stats.scrolls, 5, "{what}: {:?}", m.accel_stats);
                // The last copy's source hangs off the screen: QuickDraw's.
                assert_eq!(m.accel_stats.copies, 3, "{what}: {:?}", m.accel_stats);
                assert!(m.accel_stats.fills >= 6, "{what}: {:?}", m.accel_stats);
                assert!(
                    m.accel_stats.pixels > 1_000_000,
                    "{what}: {:?}",
                    m.accel_stats
                );
            } else {
                assert_eq!(m.accel_stats, Default::default(), "{what}");
            }
            // The cursor is shown again (CrsrVis) and not left hidden (CrsrState 0).
            use mac_cpu_68k::Bus;
            assert_ne!(m.bus.read8(0x8CC), 0, "{what}: CrsrVis");
            assert_eq!(m.bus.read16(0x8D0), 0, "{what}: CrsrState");
            frames.push((after_boot, card_frame(&m)));
            counts.push(n);
            update_regions.push(regions);
            all_steps.push(steps);
        }
        assert!(
            frames[0].0 == frames[1].0,
            "{bits} bits: the frames differ after the boot"
        );
        // Which call, if any, left different pixels (ignoring the cursor's
        // own 16x16 image, which is timing).
        for (a, b) in all_steps[0].iter().zip(&all_steps[1]) {
            let stride = a.1.len() / 600;
            let diff: Vec<(usize, usize)> = (0..a.1.len())
                .filter(|&i| a.1[i] != b.1[i])
                .map(|i| (i % stride, i / stride))
                .collect();
            let (x0, x1) = (
                diff.iter().map(|d| d.0).min().unwrap_or(0),
                diff.iter().map(|d| d.0).max().unwrap_or(0),
            );
            let (y0, y1) = (
                diff.iter().map(|d| d.1).min().unwrap_or(0),
                diff.iter().map(|d| d.1).max().unwrap_or(0),
            );
            assert!(
                diff.is_empty(),
                "{bits} bits: after {} the frames differ in {} bytes, byte columns {x0}..={x1}, rows {y0}..={y1}",
                a.0,
                diff.len()
            );
        }
        assert!(
            frames[0].1 == frames[1].1,
            "{bits} bits: the frames differ after the rectangle calls"
        );
        assert_eq!(
            update_regions[0], update_regions[1],
            "{bits} bits: ScrollRect's update regions"
        );
        // The first scroll: up 16 in (0,40)-(800,600) leaves the bottom strip.
        assert_eq!(update_regions[0][0], [10, 584, 0, 600, 800]);
        // The picture did change (the calls drew something).
        assert!(frames[0].0 != frames[0].1);
        assert!(
            counts[0] * 4 < counts[1],
            "{bits} bits: {} instructions accelerated, {} in QuickDraw",
            counts[0],
            counts[1]
        );
    }
}

/// The processor clock option: at 2x the same number of emulated frames runs
/// about twice the instructions, the Mac still starts, and its 60 Hz tick
/// keeps real time.
#[test]
fn a_faster_processor_clock_runs_more_instructions_in_the_same_time() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut per_frame = Vec::new();
    for boost in [1u32, 2] {
        let mut m = Quadra700::new(rom.clone(), 8 << 20);
        m.cpu_boost = boost;
        m.bus.scsi.attach_disk(0, hda.clone());
        to_finder(&mut m, &format!("{boost}x"));
        let ticks = |m: &mut Quadra700| {
            use mac_cpu_68k::Bus;
            m.bus.read32(0x16A)
        };
        let (t0, f0) = (ticks(&mut m), m.frames);
        let mut n = 0u64;
        while m.frames < f0 + 300 {
            m.step();
            n += 1;
        }
        let dt = ticks(&mut m) - t0;
        assert!(dt.abs_diff(300) < 12, "{boost}x: {dt} ticks in 300 frames");
        assert!(!m.cpu.halted);
        per_frame.push(n as f64 / 300.0);
    }
    let ratio = per_frame[1] / per_frame[0];
    assert!(
        (1.7..2.3).contains(&ratio),
        "instructions per frame {per_frame:?}, ratio {ratio:.2}"
    );
}

/// A real Mac OS CD image for the CD-ROM tests (`QUADRA_CD` overrides).
fn mac_os_cd() -> Option<Vec<u8>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = std::env::var("QUADRA_CD").map_or_else(
        |_| {
            mac_core::fixtures::locate(
                root.join("disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso"),
            )
        },
        std::path::PathBuf::from,
    );
    mac_core::fixtures::read(path).ok()
}

/// A working copy of the sparse System 7.5.3 disk and where it is.
fn system_7_5_3_copy(tag: &str) -> Option<std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = mac_core::fixtures::read(root.join("disks/Quadra_2047MB_ID1.hda")).ok()?;
    if !bytes.starts_with(b"MCSPARSE") {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("q700-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let copy = dir.join("disk.hda");
    std::fs::write(&copy, &bytes).ok()?;
    Some(copy)
}

fn attach_sparse(m: &mut Quadra700, path: &std::path::Path) {
    let img = mac_core::sparse::SparseImage::open(path).expect("sparse image");
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
}

/// Run until `done` holds, at most `frames` frames.
fn run_until(m: &mut Quadra700, frames: u32, mut done: impl FnMut(&mut Quadra700) -> bool) -> bool {
    for _ in 0..frames {
        if done(m) {
            return true;
        }
        m.step_frame();
    }
    done(m)
}

/// An empty CD-ROM drive on the bus used to stop the start-up at the
/// blinking question mark: the drive's CHECK CONDITION stayed in the 53C96
/// model as the status of every later read, the hard disk's included.
#[test]
fn the_quadra_700_boots_with_an_empty_cd_rom_drive() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/System_7.0.1.hda")),
    ) else {
        return;
    };
    let mut m = Quadra700::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    m.bus.scsi.attach_empty_cdrom(3);
    to_finder(&mut m, "7.0.1 with an empty CD-ROM drive");
    assert!(!m.cd_present(3));
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// A Mac OS install CD in the drive at power-on used to hang the start-up:
/// its driver map is in 2048-byte blocks, which the ROM reads without asking
/// the drive, and Apple's CD-ROM driver wants the drive's signature mode page.
#[test]
fn the_quadra_700_starts_with_a_mac_os_cd_in_the_drive() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(cd), Some(disk)) = (rom(), mac_os_cd(), system_7_5_3_copy("cdboot"))
    else {
        return;
    };
    let mut m = Quadra700::new(rom, 68 << 20);
    attach_sparse(&mut m, &disk);
    m.bus.scsi.attach_cdrom(3, cd);
    to_finder(&mut m, "7.5.3 with the Mac OS 8.0 CD");
    // Return dismisses a "not shut down properly" notice, if the disk the
    // copy was made of was left that way: the CD mounts behind it.
    run(&mut m, 600);
    m.key_event(0x24, true);
    run(&mut m, 10);
    m.key_event(0x24, false);
    assert!(
        run_until(&mut m, 1200, |m| names(m).iter().any(|v| v == "Mac OS 8")),
        "the CD is mounted: {:?}",
        names(&mut m)
    );
    assert!(!m.cpu.halted && m.fault().is_none());
    let _ = std::fs::remove_dir_all(disk.parent().expect("temp dir"));
}

/// The drive is empty at power-on; a disc put in while the Finder runs is
/// mounted by the Mac's own CD-ROM driver, leaves when the Mac is asked to
/// eject it, and mounts again when it goes back in.
#[test]
fn a_cd_goes_in_and_out_of_the_running_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(cd), Some(disk)) = (rom(), mac_os_cd(), system_7_5_3_copy("cdswap"))
    else {
        return;
    };
    let mut m = Quadra700::new(rom, 68 << 20);
    attach_sparse(&mut m, &disk);
    m.bus.scsi.attach_empty_cdrom(3);
    to_finder(&mut m, "7.5.3 with an empty CD-ROM drive");
    run(&mut m, 1200);
    // Return dismisses a "not shut down properly" notice, if there is one.
    m.key_event(0x24, true);
    run(&mut m, 10);
    m.key_event(0x24, false);
    run(&mut m, 600);
    let mounted = |m: &mut Quadra700| names(m).iter().any(|v| v == "Mac OS 8");
    assert!(!mounted(&mut m));
    assert!(!m.eject_cd(3), "nothing to eject");

    assert!(m.insert_cd(3, cd.clone()));
    assert!(!m.insert_cd(3, cd.clone()), "the drive is full");
    assert!(run_until(&mut m, 1800, mounted), "{:?}", names(&mut m));
    run(&mut m, 300);
    // The Mac has locked the tray: the button alone does nothing.
    assert!(!m.bus.scsi.eject_cdrom(3));

    assert!(m.eject_cd(3));
    assert!(
        run_until(&mut m, 1200, |m| !m.cd_present(3)),
        "the Mac ejects the disc"
    );
    assert!(!mounted(&mut m), "{:?}", names(&mut m));

    run(&mut m, 300);
    assert!(m.insert_cd(3, cd));
    assert!(run_until(&mut m, 1800, mounted), "{:?}", names(&mut m));
    assert!(!m.cpu.halted && m.fault().is_none());
    assert_eq!(app_name(&mut m), "Finder");
    let _ = std::fs::remove_dir_all(disk.parent().expect("temp dir"));
}

/// Move the pointer to (x, y) on the main screen (the Mac OS accelerates
/// the mouse, so this steers by where the pointer is).
fn point_at(m: &mut Quadra700, x: i16, y: i16) {
    use mac_core::Machine;
    for _ in 0..600 {
        let ((v, h), _) = mouse_lowmem(m);
        let (dx, dy) = (x - h, y - v);
        if dx == 0 && dy == 0 {
            break;
        }
        let step = |d: i16| d.signum() * if d.abs() > 24 { 4 } else { 1 };
        m.mouse_move(step(dx), step(dy));
        m.step_frame();
        m.step_frame();
    }
    run(m, 10);
}

/// Click at (x, y) on the main screen.
fn click(m: &mut Quadra700, x: i16, y: i16) {
    use mac_core::Machine;
    point_at(m, x, y);
    m.mouse_button(true);
    run(m, 20);
    m.mouse_button(false);
    run(m, 20);
}

/// The Anubus NuBus display under System 7.5.3's Display Manager, driven
/// through the Monitors control panel with the mouse: the colours and the
/// screen size change at once (`cscSwitchMode`, QuickDraw's screen follows),
/// the card answers the Display Manager's Status calls, and a restart comes
/// up on one screen with the size and colours chosen.
#[test]
fn monitors_switches_colours_and_size_on_the_anubus_display_and_a_restart_keeps_them() {
    use mac_core::Machine;
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(disk)) = (rom(), system_7_5_3_copy("monitors")) else {
        return;
    };
    let mut m = Quadra700::new(rom.clone(), 68 << 20);
    assert!(m.install_card_sized("D", "anubus-gfx", 32 * 1024, Some((800, 600))));
    attach_sparse(&mut m, &disk);
    to_finder(&mut m, "800x600");
    run(&mut m, 600);
    let card = |m: &Quadra700| {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        (c.size(), c.depth(), c.switches, c.opens)
    };
    let id = |m: &Quadra700, size| {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        c.sp_id_of(size).expect("a setting")
    };
    let (id_800, id_640) = (id(&m, (800, 600)), id(&m, (640, 480)));
    assert_eq!(
        card(&m),
        ((800, 600), mac_core::colorfb::Depth::Bpp1, 0, 1),
        "one screen, the size the card was given"
    );
    assert_eq!(
        (m.pram()[0x80], m.pram()[0x81]),
        (0xD, id_800),
        "parameter RAM names the setting as the start-up screen"
    );
    assert_eq!(m.main_screen().2, 100);
    // The Display Manager asked the card what it is and what it shows.
    {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        for code in [10, 12, 13, 18] {
            assert!(
                c.calls.contains(&(true, code, 0)),
                "Status {code} was asked and answered"
            );
        }
    }

    // The disk was not shut down: its notice. Then Apple menu > Control
    // Panels > Monitors.
    click(&mut m, 555, 395);
    run(&mut m, 1200);
    point_at(&mut m, 25, 10);
    m.mouse_button(true);
    run(&mut m, 40);
    point_at(&mut m, 90, 132);
    run(&mut m, 60);
    point_at(&mut m, 240, 132);
    run(&mut m, 20);
    point_at(&mut m, 240, 372);
    run(&mut m, 20);
    m.mouse_button(false);
    run(&mut m, 600);
    // Monitors opens where it was last closed on this disk: its controls
    // are found from its window.
    let (name, ox, oy) = m.front_window().expect("a window");
    assert_eq!(name, "Monitors", "the control panel opened");
    // 256 colours.
    click(&mut m, ox + 76, oy + 58);
    run(&mut m, 120);
    assert_eq!(
        card(&m),
        ((800, 600), mac_core::colorfb::Depth::Bpp8, 1, 1),
        "Monitors switched the colours through cscSwitchMode"
    );
    let (_, _, row_bytes, pixel_size) = m.main_screen();
    assert_eq!((row_bytes, pixel_size), (800, 8));
    // Options > 640 x 480 > OK, then close Monitors.
    click(&mut m, ox + 194, oy + 37);
    run(&mut m, 300);
    let (_, dx, dy) = m.front_window().expect("the Options dialog");
    assert_ne!((dx, dy), (ox, oy), "the Options dialog opened");
    click(&mut m, dx + 186, dy + 88);
    run(&mut m, 60);
    click(&mut m, dx + 279, dy + 14);
    run(&mut m, 400);
    click(&mut m, ox + 14, oy - 10);
    run(&mut m, 400);
    let (size, depth, switches, opens) = card(&m);
    assert_eq!(
        (size, depth, opens),
        ((640, 480), mac_core::colorfb::Depth::Bpp8, 1)
    );
    assert!(switches >= 2, "{switches} switches");
    let (refnum, base, row_bytes, pixel_size) = m.main_screen();
    assert!(refnum < 0);
    assert_eq!(
        (base, row_bytes, pixel_size),
        (0xD000_0000, 640, 8),
        "QuickDraw's screen is the new size"
    );
    assert_eq!(m.screen_size(), (640, 480));
    assert_eq!(app_name(&mut m), "Finder");
    {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        assert!(c.calls.contains(&(false, 10, 0)), "cscSwitchMode");
        assert!(
            c.calls.contains(&(false, 16, 0)),
            "cscSavePreferredConfiguration"
        );
        assert_eq!(c.selected_size(), Some((640, 480)));
    }
    assert_eq!(
        (m.pram()[0x80], m.pram()[0x81]),
        (0xD, id_640),
        "the Display Manager named the new setting in parameter RAM"
    );
    // The desktop was drawn again at the new size: the menu bar is white
    // from edge to edge and the desktop below it is not.
    let white = |m: &Quadra700, y: usize| {
        let f = m.color_frame().expect("a colour frame");
        assert_eq!((f.width, f.height), (640, 480));
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        px[y * 640..(y + 1) * 640]
            .iter()
            .filter(|p| *p & 0xFF_FFFF == 0xFF_FFFF)
            .count()
    };
    assert!(white(&m, 2) > 400, "{} white in the menu bar", white(&m, 2));
    assert!(
        white(&m, 470) < 400,
        "{} white at the bottom",
        white(&m, 470)
    );

    // Calls a program makes: the settings listed with cscGetNextResolution,
    // the modes of one described with cscGetVideoParameters.
    let mut listed = Vec::new();
    let mut prev = 0xFFFF_FFFEu32;
    for _ in 0..40 {
        let (r, rec, _) = m
            .guest_video_call(false, 17, &prev.to_be_bytes(), None, 20_000_000)
            .expect("an event call");
        assert_eq!(r, 0);
        let long = |i: usize| u32::from_be_bytes([rec[i], rec[i + 1], rec[i + 2], rec[i + 3]]);
        prev = long(4);
        if prev == 0xFFFF_FFFD {
            break;
        }
        listed.push((
            prev,
            long(8),
            long(12),
            u16::from_be_bytes([rec[20], rec[21]]),
        ));
    }
    assert!(listed.contains(&(u32::from(id_640), 640, 480, 0x85)));
    assert!(listed.contains(&(u32::from(id_800), 800, 600, 0x85)));
    for size in [
        (1024, 768),
        (1152, 870),
        (1280, 1024),
        (1920, 1080),
        (2560, 1440),
    ] {
        assert!(
            listed
                .iter()
                .any(|l| (l.1, l.2, l.3) == (size.0, size.1, 0x85)),
            "{size:?} up to millions"
        );
    }
    assert!(
        listed.iter().any(|l| (l.1, l.2, l.3) == (5120, 1440, 0x83)),
        "5120x1440 up to 256 colours"
    );
    let mut param = [0u8; 10];
    param[..4].copy_from_slice(&u32::from(id_800).to_be_bytes());
    param[4..6].copy_from_slice(&0x84u16.to_be_bytes());
    let (r, rec, vp) = m
        .guest_video_call(false, 18, &param, Some(6), 20_000_000)
        .expect("an event call");
    assert_eq!(r, 0);
    assert_eq!(
        u16::from_be_bytes([vp[4], vp[5]]) & 0x3FFF,
        1600,
        "rowBytes"
    );
    assert_eq!(
        (
            u16::from_be_bytes([vp[10], vp[11]]),
            u16::from_be_bytes([vp[12], vp[13]])
        ),
        (600, 800)
    );
    assert_eq!(u16::from_be_bytes([vp[32], vp[33]]), 16, "pixel size");
    assert_eq!(u32::from_be_bytes([rec[14], rec[15], rec[16], rec[17]]), 2);
    run(&mut m, 60);
    assert_eq!(app_name(&mut m), "Finder");

    // A state taken now comes back with the screen and the choice.
    let state = m.save_state();
    let mut back = Quadra700::new(rom, 68 << 20);
    back.load_state(&state)
        .expect("loads into a machine without the card");
    assert_eq!(
        (card(&back).0, card(&back).1),
        ((640, 480), mac_core::colorfb::Depth::Bpp8)
    );
    assert_eq!(back.card_selected_size(), Some((640, 480)));
    assert_eq!(back.main_screen().2, 640);
    let bytes = |m: &Quadra700| m.bus.nubus.video_card().expect("the card").1.state_bytes();
    assert!(bytes(&back) == bytes(&m), "the card's state is the same");

    // The restart: one screen, 640x480 in 256 colours.
    m.reset();
    m.bus.ram[0x910] = 0;
    to_finder(&mut m, "640x480 after the restart");
    run(&mut m, 600);
    let (size, depth, _, opens) = card(&m);
    assert_eq!(
        (size, depth, opens),
        ((640, 480), mac_core::colorfb::Depth::Bpp8, 1),
        "one screen of the chosen size and colours"
    );
    let (_, base, row_bytes, pixel_size) = m.main_screen();
    assert_eq!((base, row_bytes, pixel_size), (0xD000_0000, 640, 8));
    assert_cursor_follows(&mut m, "640x480 after the restart");
    let _ = std::fs::remove_file(&disk);
}

/// Mac OS 8.0 started from its install CD (nothing else on the bus) with the
/// Anubus display of `size` in slot D, at the Finder. A Quadra 700 whose
/// parameter RAM says 24-bit addressing is restarted by Mac OS 8 at its
/// first start: it sets the 32-bit flag, ejects the disc and restarts. That
/// first start is run here too; the second is a Mac switched on with the
/// parameter RAM the first one left and the disc in its drive.
fn mac_os_8_from_its_cd(rom: &[u8], cd: &[u8], size: (u32, u32), onboard: bool) -> Quadra700 {
    let build = |pram: Option<&[u8; 256]>| {
        let mut m = Quadra700::new(rom.to_vec(), 68 << 20);
        if let Some(pram) = pram {
            m.set_pram(pram);
        }
        assert!(m.install_card_sized("D", "anubus-gfx", 32 * 1024, Some(size)));
        if onboard {
            m.keep_onboard_video();
        }
        m.bus.scsi.attach_cdrom(3, cd.to_vec());
        m
    };
    let mut first = build(None);
    assert!(
        run_until(&mut first, 6000, |m| !m.cd_present(3)),
        "Mac OS 8 ejects its CD to restart with 32-bit addressing"
    );
    let pram = *first.pram();
    let mut m = build(Some(&pram));
    to_finder(&mut m, "Mac OS 8.0 from its CD");
    run(&mut m, 900);
    assert!(m.addressing_32bit());
    assert!(!m.cpu.halted && m.fault().is_none());
    m
}

/// The share of light pixels on line `y` of the card's picture: the menu
/// bar's line is light from edge to edge, the desktop's is not.
fn light_share(m: &Quadra700, y: u32) -> f32 {
    let f = m.bus.nubus.color_frame().expect("the card's picture");
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let (w, y) = (f.width as usize, y as usize);
    let light = px[y * w..(y + 1) * w]
        .iter()
        .filter(|&&p| p.to_be_bytes()[1..].iter().all(|&c| c > 0xB0))
        .count();
    light as f32 / w as f32
}

/// Mac OS 8.0 runs from its CD on the Quadra 700 with the Anubus display as
/// its screen, and its Display Manager switches the card to 1024x768,
/// 1920x1080 and 2560x1440 in 256 colours; each size, saved the way
/// Monitors & Sound saves it, is the screen after a restart.
///
/// Getting here took four fixes: the 53C96's interrupt bits were swapped
/// (the ROM's loop that drains a 2048-byte block it wanted 512 bytes of gave
/// up), a DMA select interrupted before its command was out (Mac OS 8's SCSI
/// Manager failed every read), `MOVE CCR,<ea>` was missing (an illegal
/// instruction in the Finder), and the 68040 trapped the floating-point
/// instructions a real one leaves to software with a frame the ROM's handler
/// does not take (system error 10).
#[test]
fn mac_os_8_runs_from_its_cd_on_the_anubus_display_and_keeps_a_size_chosen_there() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(cd)) = (rom(), mac_os_cd()) else {
        return;
    };
    let mut m = mac_os_8_from_its_cd(&rom, &cd, (800, 600), false);
    assert_eq!(names(&mut m), ["Mac OS 8"], "the CD is the start-up disk");
    assert_eq!(
        m.front_window().map(|w| w.0).as_deref(),
        Some("Mac OS 8"),
        "the Finder shows the CD's window"
    );
    let card = |m: &Quadra700| {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        (c.size(), c.depth(), c.opens, c.selected_size())
    };
    use mac_core::colorfb::Depth::{Bpp1, Bpp8};
    assert_eq!(card(&m), ((800, 600), Bpp1, 1, Some((800, 600))));
    assert_eq!(m.screens().len(), 1);
    assert_eq!(m.main_screen().1, 0xD000_0000);
    assert!(light_share(&m, 5) > 0.9 && light_share(&m, 300) < 0.7);

    for size in [(1024u32, 768u32), (1920, 1080), (2560, 1440)] {
        let what = format!("{}x{}", size.0, size.1);
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        let id = c.sp_id_of(size).expect("a setting of the card");
        // DMSetDisplayMode to 256 colours at the new size.
        assert_eq!(
            m.guest_set_display_mode(u32::from(id), 0x83, 50_000_000),
            Some(0),
            "{what}"
        );
        run(&mut m, 300);
        assert_eq!((card(&m).0, card(&m).1), (size, Bpp8), "{what}");
        let (_, base, row_bytes, pixel_size) = m.main_screen();
        assert_eq!(
            (base, u32::from(row_bytes), pixel_size),
            (0xD000_0000, size.0, 8),
            "{what}: QuickDraw's screen"
        );
        assert_eq!(
            m.screens()[0].1,
            [0, 0, size.1 as i16, size.0 as i16],
            "{what}: the screen's rectangle"
        );
        assert!(
            light_share(&m, 5) > 0.9 && light_share(&m, size.1 / 2) < 0.7,
            "{what}: the menu bar and the desktop are drawn at the new width"
        );
        // DMSaveScreenPrefs. The CD is locked, so the preferences file is
        // not written (wPrErr); the driver is told all the same.
        assert_eq!(m.guest_save_screen_prefs(50_000_000), Some(-44), "{what}");
        assert_eq!(card(&m).3, Some(size), "{what}: the card's setting");
        run(&mut m, 60);

        // The restart: one screen of that size. (Colours come from the
        // preferences file, which this disk cannot keep.)
        m.reset();
        m.bus.ram[0x910] = 0;
        to_finder(&mut m, &what);
        run(&mut m, 600);
        assert_eq!(card(&m), (size, Bpp1, 1, Some(size)), "{what} restarted");
        let (_, base, row_bytes, pixel_size) = m.main_screen();
        assert_eq!(
            (base, u32::from(row_bytes), pixel_size),
            (0xD000_0000, size.0 / 8, 1),
            "{what} restarted"
        );
        assert_eq!(
            m.pram()[0x80..0x82],
            [0x0D, id],
            "{what}: the start-up screen"
        );
        assert!(light_share(&m, 5) > 0.9 && light_share(&m, size.1 / 2) < 0.7);
        assert_eq!(names(&mut m), ["Mac OS 8"]);
        assert!(!m.cpu.halted && m.fault().is_none());
    }
}

/// With the on-board video's monitor left connected the Quadra 700 has two
/// screens under Mac OS 8: the DAFB's 640x480 with the menu bar, and the
/// Anubus display's 1024x768 to its right.
#[test]
fn mac_os_8_has_two_screens_with_the_on_board_video_beside_the_anubus_display() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(cd)) = (rom(), mac_os_cd()) else {
        return;
    };
    let mut m = mac_os_8_from_its_cd(&rom, &cd, (1024, 768), true);
    let screens = m.screens();
    assert_eq!(screens.len(), 2, "{screens:x?}");
    let (main, second) = (screens[0], screens[1]);
    assert_eq!(
        main.0,
        m.main_screen(),
        "the on-board video is the main screen"
    );
    assert_eq!((main.0 .1, main.1), (0xF900_1000, [0, 0, 480, 640]));
    assert_eq!(
        (second.0 .1, second.0 .2, second.0 .3, second.1),
        (0xD000_0000, 128, 1, [0, 640, 768, 1664]),
        "the card's screen, to the right"
    );
    assert_ne!(main.0 .0, second.0 .0, "two drivers");
    let (_, c) = m.bus.nubus.video_card().expect("the card");
    assert_eq!((c.size(), c.opens), ((1024, 768), 1));
    assert_eq!(m.screen_size(), (640, 480), "the machine's picture");
    // The card shows desktop, without a menu bar.
    assert!(light_share(&m, 5) < 0.7 && light_share(&m, 384) < 0.7);
    assert_eq!(names(&mut m), ["Mac OS 8"]);
}

/// System 7.5.3 on the Anubus display, on a disk that can be written: the
/// Display Manager switches the screen to `size` in 256, thousands and
/// millions of colours. At each the card's frame, QuickDraw's pixel map and
/// the picture agree at once (width, height, bytes a row, pixel size). Each,
/// saved with `DMSaveScreenPrefs`, is the screen after a warm restart, where
/// the Mac OS restores the colours with a mode switch while it starts; the
/// last also after the Mac was switched off and on (a new machine with the
/// parameter RAM, the disk and the card's setting, as the application
/// builds it).
fn display_matrix(tag: &str, size: (u32, u32)) {
    use mac_core::colorfb::Depth;
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Some(rom), Some(disk)) = (rom(), system_7_5_3_copy(tag)) else {
        return;
    };
    let what = format!("{}x{}", size.0, size.1);
    let build = |start: (u32, u32), pram: Option<&[u8; 256]>| {
        let mut m = Quadra700::new(rom.clone(), 68 << 20);
        if let Some(pram) = pram {
            m.set_pram(pram);
        }
        assert!(m.install_card_sized("D", "anubus-gfx", 32 * 1024, Some(start)));
        attach_sparse(&mut m, &disk);
        m
    };
    // To the Finder; Return dismisses a "not shut down properly" notice.
    let start = |m: &mut Quadra700, what: &str| {
        to_finder(m, what);
        run(m, 600);
        m.key_event(0x24, true);
        run(m, 10);
        m.key_event(0x24, false);
        run(m, 300);
        assert!(!m.cpu.halted && m.fault().is_none(), "{what}");
    };
    // The card, the frame it hands to the window and QuickDraw's screen
    // are one mode: `size` at `depth`.
    let check = |m: &mut Quadra700, depth: Depth, what: &str| {
        let bytes = match depth {
            Depth::Bpp8 => 1,
            Depth::Bpp16 => 2,
            _ => 4,
        };
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        assert_eq!((c.size(), c.depth(), c.opens), (size, depth, 1), "{what}");
        let f = m.bus.nubus.color_frame().expect("the card's picture");
        assert_eq!(
            (f.width, f.height, f.depth, f.stride),
            (size.0, size.1, depth, (size.0 * bytes) as usize),
            "{what}: the frame"
        );
        assert!(f.vram.len() >= f.stride * f.height as usize, "{what}");
        assert_eq!(m.screen_size(), size, "{what}: the reported screen");
        let (_, base, row_bytes, pixel_size) = m.main_screen();
        assert_eq!(
            (base, u32::from(row_bytes), u32::from(pixel_size)),
            (0xD000_0000, size.0 * bytes, bytes * 8),
            "{what}: QuickDraw's screen"
        );
        assert_eq!(
            m.screens(),
            [(m.main_screen(), [0, 0, size.1 as i16, size.0 as i16])],
            "{what}: one screen"
        );
        assert!(
            light_share(m, 5) > 0.9 && light_share(m, size.1 - 4) < 0.7,
            "{what}: the menu bar and the desktop are drawn at this size"
        );
    };

    // The card starts at another size than the one under test.
    let first = if size == (800, 600) {
        (640, 480)
    } else {
        (800, 600)
    };
    let mut m = build(first, None);
    start(&mut m, "the first start");
    let id = {
        let (_, c) = m.bus.nubus.video_card().expect("the card");
        assert_eq!(c.size(), first);
        c.sp_id_of(size).expect("a setting of the card")
    };
    for (mode, depth) in [
        (0x83u32, Depth::Bpp8),
        (0x84, Depth::Bpp16),
        (0x85, Depth::Bpp24),
    ] {
        let what = format!("{what} {depth:?}");
        assert_eq!(
            m.guest_set_display_mode(u32::from(id), mode, 50_000_000),
            Some(0),
            "{what}: DMSetDisplayMode"
        );
        // The same step: nothing has run since the driver's call.
        check(&mut m, depth, &format!("{what} at the switch"));
        run(&mut m, 300);
        check(&mut m, depth, &format!("{what} switched"));
        assert_eq!(m.guest_save_screen_prefs(50_000_000), Some(0), "{what}");
        assert_eq!(m.card_selected_size(), Some(size), "{what}");
        run(&mut m, 120);

        // A warm restart: the card starts at the size, and the Mac OS
        // brings the colours back with a switch of its own on the way.
        let switches = m.bus.nubus.video_card().expect("the card").1.switches;
        m.reset();
        m.bus.ram[0x910] = 0;
        start(&mut m, &format!("{what} after a warm restart"));
        check(&mut m, depth, &format!("{what} after a warm restart"));
        assert!(
            m.bus.nubus.video_card().expect("the card").1.switches > switches,
            "{what}: the colours were restored by a mode switch during the start"
        );
        assert_eq!(m.pram()[0x80..0x82], [0x0D, id], "{what}");
    }

    // Switched off and on.
    let pram = *m.pram();
    let chosen = m.card_selected_size().expect("the card's setting");
    drop(m);
    let mut m = build(chosen, Some(&pram));
    start(&mut m, &format!("{what} after a cold start"));
    check(&mut m, Depth::Bpp24, &format!("{what} after a cold start"));
    drop(m);
    let _ = std::fs::remove_dir_all(disk.parent().expect("temp dir"));
}

#[test]
fn the_display_manager_switches_the_anubus_display_to_640x480_at_every_depth_and_restarts_keep_it()
{
    display_matrix("matrix640", (640, 480));
}

#[test]
fn the_display_manager_switches_the_anubus_display_to_1024x768_at_every_depth_and_restarts_keep_it()
{
    display_matrix("matrix1024", (1024, 768));
}

#[test]
fn the_display_manager_switches_the_anubus_display_to_1920x1080_at_every_depth_and_restarts_keep_it(
) {
    display_matrix("matrix1920", (1920, 1080));
}

#[test]
fn the_display_manager_switches_the_anubus_display_to_2560x1440_at_every_depth_and_restarts_keep_it(
) {
    display_matrix("matrix2560", (2560, 1440));
}

/// A mixed-mode CD from its cue sheet (Quake II's: a Toast HFS data track,
/// then ten audio tracks in the same `.bin`) in the drive of a Quadra 700
/// starting System 7.5.3: the Finder mounts the data track, and Apple's
/// CD-ROM driver, asked to play track 2 (`_Control` 104, AudioPlay, by
/// track), sends READ SUB-CHANNEL, MODE SENSE for the audio page and PLAY
/// AUDIO MSF from the track's start to its end, then PAUSE/RESUME for
/// AudioPause. What the drive plays is the `.bin`'s samples for that
/// track, at the volume the driver set.
#[test]
fn a_mixed_mode_cd_mounts_and_its_driver_plays_an_audio_track_on_the_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cue = mac_core::fixtures::locate(
        root.join("disks/Macintosh/Games/Quake2-Mac-1999/Quake-2-Mac-1999.cue"),
    );
    if !mac_core::fixtures::exists(&cue) {
        return;
    }
    let (Some(rom), Ok(disk)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/Quadra_2047MB_ID1.hda")),
    ) else {
        return;
    };
    if !disk.starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("Quadra_2047MB_ID1.hda is not the sparse 7.5.3 disk");
        return;
    }
    let scratch = mac_core::fixtures::ScratchDir::new("q700-cd-audio");
    let copy = scratch.join("disk.hda");
    std::fs::write(&copy, &disk).expect("disk copy");
    let disc = mac_core::cdda::load_cue(&cue).expect("the cue sheet");
    let mut m = Quadra700::new(rom, 68 << 20);
    attach_sparse(&mut m, &copy);
    m.bus.scsi.attach_cdrom(3, disc.data.clone());
    m.bus.scsi.set_cd_audio(3, Some(disc.audio.clone()));
    to_finder(&mut m, "7.5.3 with the Quake II CD");
    run(&mut m, 600);
    // Return dismisses a "not shut down properly" notice, if any.
    m.key_event(0x24, true);
    run(&mut m, 10);
    m.key_event(0x24, false);
    assert!(
        run_until(&mut m, 1200, |m| names(m).iter().any(|v| v == "QUAKE2")),
        "the data track is mounted: {:?}",
        names(&mut m)
    );
    // The CD-ROM driver's drive (the last in the drive queue).
    let (drive, refnum) = m.drive_queue().last().map(|d| (d.0, d.3)).expect("drives");
    let log_from = m.bus.scsi.check_log.len();
    // AudioPlay: by track (2), track 2 (BCD), a start address, stereo.
    let (err, _) = m
        .guest_driver_call(
            refnum,
            drive,
            true,
            104,
            &[0, 2, 0, 0, 0, 2, 0, 0, 0, 9],
            50_000_000,
        )
        .expect("an event call");
    assert_eq!(err, 0, "AudioPlay");
    let player = m.bus.scsi.cd_players().next().expect("the drive's player");
    assert!(player.playing(), "the drive plays");
    let volume = player.audio_page();
    let (vl, vr) = (i32::from(volume[9]), i32::from(volume[11]));
    // Track 2 starts at 42:33:39 in the file (its pre-gap is not in it).
    // Two seconds.
    let mut out = vec![0i16; 2 * 44_100 * 2];
    player.mix(&mut out, 44_100, 2);
    let bin = std::fs::read(cue.with_extension("bin")).expect("the .bin");
    let at = ((42 * 60 + 33) * 75 + 39) * 2352;
    let want: Vec<i16> = bin[at..at + out.len() * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let v = i32::from(i16::from_le_bytes([b[0], b[1]]));
            (v * if i % 2 == 0 { vl } else { vr } / 255) as i16
        })
        .collect();
    assert!(
        want.iter().any(|&v| v != 0),
        "the track's first two seconds have sound"
    );
    assert_eq!(out, want, "the mix is track 2's first samples");
    // AudioPause.
    let (err, _) = m
        .guest_driver_call(refnum, drive, true, 105, &[0, 0, 0, 1], 50_000_000)
        .expect("an event call");
    assert_eq!(err, 0, "AudioPause");
    assert!(!m.bus.scsi.cd_players().any(|p| p.playing()), "paused");
    assert_eq!(m.bus.scsi.check_log.len(), log_from, "no command refused");
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// Mac OS 8.1 (the last Mac OS for the 68040) starts from its HFS volume,
/// wrapped with Apple's SCSI driver, on a Quadra 700 with 68 MB, and
/// reaches the Finder: the System says it is 8.1 (`SysVersion`, `$15A`),
/// and the processor has not stopped or faulted.
#[test]
fn mac_os_8_1_reaches_the_finder_on_the_quadra_700() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Some(rom), Ok(hfv), Ok(driver)) = (
        rom(),
        mac_core::fixtures::read(root.join("disks/Macintosh/Volumes/Mac OS 8.1.hfv")),
        mac_core::fixtures::read(root.join("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    let disk = mac_core::hda::ensure_partitioned(&hfv, Some(&driver)).expect("wrapped");
    let mut m = Quadra700::new(rom, 68 << 20);
    m.bus.scsi.attach_disk(0, disk);
    let mut frames = 0;
    while app_name(&mut m) != "Finder" && frames < 9000 {
        m.step_frame();
        frames += 1;
    }
    assert_eq!(
        app_name(&mut m),
        "Finder",
        "no Finder after {frames} frames"
    );
    run(&mut m, 300);
    use mac_cpu_68k::Bus;
    assert_eq!(m.bus.read16(0x15A), 0x0810, "SysVersion");
    assert!(!m.cpu.halted && m.fault().is_none());
}
