//! Macintosh LC 580 / Performa 580CD (the Quadra 630 family's board)
//! against its ROM (1 MB, checksum 06684214). Skipped when the ROM or the
//! disk is absent and in debug builds.
//!
//! The ROM identifies the board by its machine ID at `$5FFF_FFFC`, sizes
//! the RAM, sets Valkyrie's 640x480 mode, and starts System 7.5.3 from
//! SCSI (the 53C96) to the Finder in colour, and the Performa CD (System
//! 7.5.1 for the 580) from a SCSI CD-ROM drive to its Launcher. The ROM's
//! own ATA driver starts it from an ATA disk too. A blank ATA disk takes the
//! Performa CD's Internal HD Format and Restore All Software and then
//! starts the machine on its own; Drive Setup (from the Mac OS 8 CD)
//! initializes one as well. Each test works on its own copy of the disk in
//! a scratch folder or in memory.

use mac_classic::q630::Quadra630;
use mac_classic::Guest68k;
use mac_core::Machine;

fn repo(rel: &str) -> std::path::PathBuf {
    mac_core::fixtures::locate(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

const PERFORMA_CD: &str =
    "disks/Macintosh/System Software (extracted)/Performa 580CD/Performa CD.toast";
const MAC_OS_8_CD: &str = "disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso";
const IICI_7_5_3: &str =
    "disks/Macintosh/System Software (extracted)/Installed Base Images/System 7.5.3 - IIci 80MB.hda";

/// The ROM, or `None` (said) in a debug build or when it is missing.
fn rom() -> Option<Vec<u8>> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    mac_core::fixtures::read_any(&[repo(
        "roms/68040/MacLC630-Quadra630-Performa630_06684214.rom",
    )])
    .filter(|r| r.len() == 0x10_0000 && r[..4] == [0x06, 0x68, 0x42, 0x14])
}

fn run(m: &mut Quadra630, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// Run until the Finder is the application, at most `max` frames.
fn to_the_finder(m: &mut Quadra630, max: u32) {
    let mut frames = 0;
    while !m.finder_running() && frames < max {
        m.step_frame();
        frames += 1;
    }
    assert!(
        m.finder_running(),
        "no Finder after {frames} frames; pc={:08X}",
        m.cpu.pc
    );
    run(m, 300);
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// The pointer ($830 Mouse: v, h).
fn pointer(m: &mut Quadra630) -> (i16, i16) {
    (m.g16(0x830) as i16, m.g16(0x832) as i16)
}

/// More than black and white on two rows of the screen.
fn in_colour(m: &Quadra630) -> bool {
    let f = m.color_frame().expect("Valkyrie's frame");
    let mut seen = std::collections::HashSet::new();
    for row in [5usize, 300] {
        for x in 0..f.stride {
            seen.insert(f.vram[row * f.stride + x]);
        }
    }
    seen.len() > 2
}

#[test]
fn system_7_5_3_starts_on_the_lc_580_in_colour_from_scsi() {
    let Some(rom) = rom() else {
        return;
    };
    let Ok(disk) = mac_core::fixtures::read(repo(IICI_7_5_3)) else {
        return;
    };
    let dir = mac_core::fixtures::ScratchDir::new("lc580-scsi");
    let mut m = Quadra630::new_lc580(rom, 8 << 20);
    m.set_clock_unix(1_000_000_000);
    m.attach_scsi_disk(0, disk);
    to_the_finder(&mut m, 4000);
    assert!(!m.bus.overlay());
    assert!(m.bus.scsi.blocks_read > 2000);
    assert!(m.bus.cuda.autopoll, "the ROM asked Cuda to poll the bus");
    assert_eq!(m.screen_size(), (640, 480));
    assert!(in_colour(&m));
    let volumes = m.mounted_volumes();
    assert!(
        volumes.iter().any(|(name, _)| name == "Macintosh HD"),
        "{volumes:?}"
    );
    // The keyboard: KeyMap ($174) follows a key held and let go ('A', code 0).
    m.key_event(0x00, true);
    run(&mut m, 10);
    assert_eq!(m.g32(0x174) >> 24, 0x01, "A is down");
    m.key_event(0x00, false);
    run(&mut m, 10);
    assert_eq!(m.g32(0x174), 0, "A is up");
    // The mouse.
    let before = pointer(&mut m);
    for _ in 0..30 {
        m.mouse_move(4, 3);
        m.step_frame();
    }
    run(&mut m, 30);
    let after = pointer(&mut m);
    assert!(
        after.0 > before.0 + 40 && after.1 > before.1 + 60,
        "{before:?} -> {after:?}"
    );
    // A state saved to a file loads into another LC 580 and runs on.
    let path = dir.join("lc580.state");
    std::fs::write(&path, m.save_state()).expect("write the state");
    let mut back = Quadra630::new_lc580(m.bus.rom.clone(), 8 << 20);
    back.load_state(&std::fs::read(&path).expect("read the state"))
        .expect("the state loads");
    assert_eq!(back.cpu.pc, m.cpu.pc);
    let before = pointer(&mut back);
    for _ in 0..30 {
        back.mouse_move(4, 3);
        back.step_frame();
    }
    run(&mut back, 30);
    let after = pointer(&mut back);
    assert!(after.1 > before.1 + 60, "{before:?} -> {after:?}");
    assert!(back.finder_running() && !back.cpu.halted);
}

/// The ROM's RAM sizing finds every size the profile offers.
#[test]
fn the_lc_580_starts_with_4_and_32_mb() {
    let Some(rom) = rom() else {
        return;
    };
    let Ok(disk) = mac_core::fixtures::read(repo(IICI_7_5_3)) else {
        return;
    };
    for mb in [4usize, 32] {
        let mut m = Quadra630::new_lc580(rom.clone(), mb << 20);
        m.attach_scsi_disk(0, disk.clone());
        to_the_finder(&mut m, 4000);
        // Where the ROM leaves the top of physical RAM in low memory
        // ($1EF8, as on the LC III; `MemTop` holds something else by now).
        assert_eq!(m.g32(0x1EF8), (mb << 20) as u32, "{mb} MB");
    }
}

/// The Performa CD (System 7.5.1 with the 580's support) starts from a
/// SCSI CD-ROM drive at ID 3 to its Finder, with the volume on the desktop.
/// A blank disk at ID 0 (passed over for start-up) is mounted after the
/// Finder starts (the boot mounts only its own volume), and the Finder
/// writes its desktop files to it. (Disk First Aid's writes from a buffer
/// that is not long aligned, which start in the 53C96's FIFO, are
/// `mac_devices::ncr53c96`'s test `fifo_bytes_go_out_before_a_dma_write`.)
#[test]
fn the_performa_cd_starts_to_its_finder_and_mounts_a_blank_disk() {
    let Some(rom) = rom() else {
        return;
    };
    let (Ok(cd), Ok(driver)) = (
        mac_core::fixtures::read(repo(PERFORMA_CD)),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    let bare = mac_core::hfs_write::build_empty_volume("Second", 8 << 20, 0).unwrap();
    let disk = mac_core::hda::ensure_partitioned(&bare, Some(&driver)).unwrap();
    let mut m = Quadra630::new_lc580(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, disk);
    m.bus.scsi.attach_cdrom(3, cd);
    to_the_finder(&mut m, 6000);
    assert!(in_colour(&m));
    let mut frames = 0;
    while frames < 1200 && !m.mounted_volumes().iter().any(|(n, _)| n == "Second") {
        run(&mut m, 30);
        frames += 30;
    }
    run(&mut m, 600);
    assert!(!m.cpu.halted && m.fault().is_none());
    let volumes = m.mounted_volumes();
    for name in ["Performa CD", "Second"] {
        assert!(
            volumes.iter().any(|(n, _)| n == name),
            "{name}: {volumes:?}"
        );
    }
    assert!(m.finder_running(), "pc={:08X}", m.cpu.pc);
    // Reset while Cuda has an answer waiting (an ADB or clock packet): the
    // Mac starts again, the disk mounts again. (The answer used to stay,
    // and the ROM's first packet after the reset waited for ever on a
    // black screen.)
    let mut steps = 0;
    while !(m.bus.cuda.busy() && m.bus.via.pb_pins() & 0x08 == 0) && steps < 20_000_000 {
        m.step();
        steps += 1;
    }
    assert!(m.bus.via.pb_pins() & 0x08 == 0, "no answer from Cuda seen");
    Machine::reset(&mut m);
    // The old Finder's name stays in low memory until the ROM rewrites it.
    let mut frames = 0;
    while m.finder_running() && frames < 2000 {
        run(&mut m, 10);
        frames += 10;
    }
    assert!(
        !m.finder_running(),
        "the ROM never got going: pc={:08X}",
        m.cpu.pc
    );
    to_the_finder(&mut m, 6000);
    let mut frames = 0;
    while frames < 1200 && !m.mounted_volumes().iter().any(|(n, _)| n == "Second") {
        run(&mut m, 30);
        frames += 30;
    }
    let volumes = m.mounted_volumes();
    assert!(
        volumes.iter().any(|(n, _)| n == "Second"),
        "after the reset: {volumes:?}"
    );
    // The Finder wrote to the new volume (its Desktop files).
    let written = m.bus.scsi.disk_at(0).expect("the disk at ID 0");
    let fresh = mac_core::hda::ensure_partitioned(
        &mac_core::hfs_write::build_empty_volume("Second", 8 << 20, 0).unwrap(),
        Some(&driver),
    )
    .unwrap();
    assert_ne!(written, &fresh[..], "nothing was written to the disk");
}

/// With no start-up disk the ROM waits, looking at the drives again and
/// again: the Performa CD put into the empty drive then starts the Mac.
#[test]
fn a_cd_put_in_while_the_lc_580_waits_for_a_disk_starts_it() {
    let Some(rom) = rom() else {
        return;
    };
    let Ok(cd) = mac_core::fixtures::read(repo(PERFORMA_CD)) else {
        return;
    };
    let mut m = Quadra630::new_lc580(rom, 8 << 20);
    m.bus.scsi.attach_empty_cdrom(3);
    run(&mut m, 900);
    assert!(!m.finder_running());
    assert!(m.insert_cd(3, cd));
    to_the_finder(&mut m, 5000);
    let volumes = m.mounted_volumes();
    assert!(
        volumes.iter().any(|(name, _)| name == "Performa CD"),
        "{volumes:?}"
    );
}

/// A disk partitioned for SCSI (Apple HD SC Setup's driver, no ATA
/// driver) on the ATA bus: the ROM identifies the drive, tests its data
/// path (WRITE and READ BUFFER), and its own ATA driver starts System 7.5.3
/// from the HFS partition.
#[test]
fn a_scsi_partitioned_disk_on_the_ata_bus_starts_the_lc_580() {
    let Some(rom) = rom() else {
        return;
    };
    let Ok(disk) = mac_core::fixtures::read(repo(IICI_7_5_3)) else {
        return;
    };
    let mut m = Quadra630::new_lc580(rom, 8 << 20);
    m.attach_ata_disk(0, disk);
    to_the_finder(&mut m, 4000);
    let volumes = m.mounted_volumes();
    assert_eq!(volumes.len(), 1, "{volumes:?}");
    assert_eq!(m.bus.ata.error_count, 0, "{:02X?}", m.bus.ata.errors);
    assert!(in_colour(&m));
}

/// The running application's name (`CurApName`).
fn app(m: &mut Quadra630) -> String {
    (0..m.g8(0x910).min(31))
        .map(|i| m.g8(0x911 + u32::from(i)) as char)
        .collect()
}

/// The pointer (`RawMouse`) to (x, y) through the ADB mouse, closed loop.
fn point(m: &mut Quadra630, x: i32, y: i32) {
    for _ in 0..200 {
        let (h, v) = (
            i32::from(m.g16(0x82E) as i16),
            i32::from(m.g16(0x82C) as i16),
        );
        let (dx, dy) = (x - h, y - v);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            return;
        }
        m.mouse_move(
            (dx / 2 + dx.signum()).clamp(-20, 20) as i16,
            (dy / 2 + dy.signum()).clamp(-20, 20) as i16,
        );
        run(m, 2);
    }
}

fn click(m: &mut Quadra630, x: i32, y: i32, times: u32) {
    point(m, x, y);
    for _ in 0..times {
        m.mouse_button(true);
        run(m, 3);
        m.mouse_button(false);
        run(m, 3);
    }
    run(m, 6);
}

/// Run until `done` holds, at most `max` frames (checked every 30).
fn until(m: &mut Quadra630, max: u32, what: &str, done: impl Fn(&mut Quadra630) -> bool) {
    let mut f = 0;
    while !done(m) {
        assert!(
            f < max,
            "{what}: not after {max} frames (pc={:08X})",
            m.cpu.pc
        );
        run(m, 30);
        f += 30;
    }
}

/// The disk's volume has a System Folder with a Finder in it.
fn has_a_finder(disk: &[u8]) -> bool {
    let Ok(vol) = mac_core::hfs_read::Volume::open(&disk) else {
        return false;
    };
    let Some(folder) = vol.children(2).find(|e| e.dir && e.name == "System Folder") else {
        return false;
    };
    let found = vol.children(folder.id).any(|e| e.name == "Finder");
    found
}

fn mounted(m: &mut Quadra630, name: &str) -> bool {
    m.mounted_volumes().iter().any(|(n, _)| n == name)
}

/// The Performa 580CD's own install path on its internal ATA disk:
///
/// 1. A blank 250 MB ATA disk and the Performa CD. The ROM's ATA driver
///    puts the drive in the drive queue (its data-path test uses WRITE and
///    READ BUFFER, which the drive has to take), and the Finder offers to
///    initialize the unreadable disk: cancelled. The Launcher's Internal
///    HD Format initializes it: a bare HFS volume "Untitled", no partition
///    map.
/// 2. Restore All Software fills it (System 7.5.1 with the Performa
///    software) and restarts the Mac through the processor's RESET
///    instruction.
/// 3. The CD taken out: the Mac starts from the ATA disk alone to its
///    Finder, then restarts from the Finder's Special menu and comes back.
#[test]
fn internal_hd_format_and_restore_all_software_make_an_ata_disk_that_starts_the_lc_580() {
    let Some(rom) = rom() else {
        return;
    };
    let Ok(performa) = mac_core::fixtures::read(repo(PERFORMA_CD)) else {
        return;
    };
    let mut m = Quadra630::new_lc580(rom, 8 << 20);
    m.attach_ata_disk(0, vec![0; 250 << 20]);
    m.bus.scsi.attach_cdrom(3, performa);
    to_the_finder(&mut m, 6000);
    run(&mut m, 200);
    click(&mut m, 363, 230, 1); // Cancel the Finder's "initialize?"
    run(&mut m, 100);

    // 1. Internal HD Format.
    click(&mut m, 427, 408, 1); // the Launcher's Internal HD Format
    until(&mut m, 3000, "Internal HD Format", |m| {
        app(m) == "Internal HD Format"
    });
    run(&mut m, 300);
    click(&mut m, 264, 226, 1); // Initialize
    run(&mut m, 100);
    click(&mut m, 394, 216, 1); // OK: "Initializing will erase all your data"
    until(&mut m, 6000, "the initialized volume", |m| {
        mounted(m, "Untitled")
    });
    assert_eq!(m.bus.ata.error_count, 0, "{:02X?}", m.bus.ata.errors);
    let disk = m.ata_disk(0).expect("the disk");
    assert_eq!(&disk[1024..1026], b"BD", "an HFS volume at block 0");
    assert_ne!(&disk[512..514], b"PM", "no partition map");
    run(&mut m, 300);
    click(&mut m, 319, 207, 1); // OK: "completed successfully"
    run(&mut m, 60);
    click(&mut m, 388, 226, 1); // Done
    run(&mut m, 60);

    // 2. Restore All Software.
    click(&mut m, 145, 408, 1); // the Launcher's Restore All Software
    until(&mut m, 3000, "Restore All Software", |m| {
        app(m) == "Restore All Software"
    });
    run(&mut m, 900);
    // Continue; it is done when the System Folder holds a Finder again.
    click(&mut m, 519, 402, 1);
    until(&mut m, 9000, "the restored System Folder", |m| {
        m.ata_disk(0).is_some_and(has_a_finder)
    });
    run(&mut m, 900);
    let resets = m.bus.resets;
    click(&mut m, 120, 402, 1); // Restart
    run(&mut m, 120);
    assert!(m.bus.resets > resets, "the restart's RESET");
    assert!(m.bus.scsi.eject_cdrom(3));

    // 3. From the ATA disk alone, and a restart from the Finder.
    until(&mut m, 9000, "the Finder from the ATA disk", |m| {
        m.finder_running() && mounted(m, "Untitled")
    });
    run(&mut m, 2400);
    let volumes = m.mounted_volumes();
    assert_eq!(volumes.len(), 1, "{volumes:?}");
    let resets = m.bus.resets;
    point(&mut m, 230, 9);
    m.mouse_button(true);
    run(&mut m, 30);
    point(&mut m, 240, 123); // Special > Restart
    run(&mut m, 10);
    m.mouse_button(false);
    until(&mut m, 3000, "the restart", |m| m.bus.resets > resets);
    until(&mut m, 9000, "the Finder after the restart", |m| {
        m.finder_running() && mounted(m, "Untitled")
    });
    run(&mut m, 300);
    assert!(!m.cpu.halted && m.fault().is_none());
    assert!(in_colour(&m));
}

/// Drive Setup 1.3 (the Mac OS 8 CD's Utilities) on a blank 250 MB ATA
/// disk, with the Mac OS 8 CD at ID 3: the Finder's offer to initialize the
/// unreadable disk is cancelled, and Drive Setup initializes it with a
/// partition map and Apple's ATA driver. Its data-path test uses WRITE
/// BUFFER (`$E8`), which the drive has to take. The Performa CD then
/// mounts the volume (the ROM's `ATALOAD` loads the driver).
#[test]
fn drive_setup_from_the_mac_os_8_cd_initializes_an_ata_disk_the_lc_580_mounts() {
    let Some(rom) = rom() else {
        return;
    };
    let (Ok(os8), Ok(performa)) = (
        mac_core::fixtures::read(repo(MAC_OS_8_CD)),
        mac_core::fixtures::read(repo(PERFORMA_CD)),
    ) else {
        return;
    };
    // 1. Drive Setup, under Mac OS 8 started from its CD.
    let mut m = Quadra630::new_lc580(rom.clone(), 8 << 20);
    m.attach_ata_disk(0, vec![0; 250 << 20]);
    m.bus.scsi.attach_cdrom(3, os8);
    to_the_finder(&mut m, 6000);
    run(&mut m, 600);
    // Mac OS 8's ATA software has the blank drive in the drive queue; the
    // mount after the Finder starts finds no volume on it and the Finder
    // offers to initialize it, as on a real Mac. Cancel: Drive Setup
    // does it with Apple's ATA driver.
    click(&mut m, 363, 230, 1);
    run(&mut m, 120);
    click(&mut m, 341, 195, 2); // the CD window's Utilities folder
    run(&mut m, 300);
    click(&mut m, 218, 165, 2); // Drive Setup
    until(&mut m, 3000, "Drive Setup", |m| app(m) == "Drive Setup");
    run(&mut m, 600);
    click(&mut m, 80, 105, 1); // the ATA drive, "<not initialized>"
    run(&mut m, 60);
    click(&mut m, 256, 250, 1); // Initialize...
    run(&mut m, 300);
    click(&mut m, 279, 249, 1); // Initialize
    until(&mut m, 6000, "the initialized volume", |m| {
        mounted(m, "untitled")
    });
    assert_eq!(m.bus.ata.error_count, 0, "{:02X?}", m.bus.ata.errors);
    let disk = m.ata_disk(0).expect("the disk").to_vec();
    let map = &disk[512..8 * 512];
    assert!(
        map.windows(16).any(|w| w == b"Apple_Driver_ATA"),
        "Apple's ATA driver partition"
    );

    // 2. The Performa CD: the driver loads and the volume mounts.
    let mut m = Quadra630::new_lc580(rom, 8 << 20);
    m.attach_ata_disk(0, disk);
    m.bus.scsi.attach_cdrom(3, performa);
    to_the_finder(&mut m, 6000);
    until(&mut m, 1200, "the ATA volume", |m| mounted(m, "untitled"));
    assert_eq!(m.bus.ata.error_count, 0, "{:02X?}", m.bus.ata.errors);
}

const SYSTEM_7_5_3_CD: &str = "disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso";

/// Two start-ups in a row with the PRAM the first left, kept in a file as
/// the desktop app keeps it, and the disk as the first left it, from
/// System 7.5.3 on a SCSI disk and from the System 7.5.3 CD. On the
/// Power Mac 8500 the second start ended in a bus error (Cuda's answer to
/// I2C probes of absent chips; docs/power-mac-8500.md). The LC 580's Cuda
/// answers the same probes the same way, but a 68040 runs the 68k code and
/// the ROM is at `0x40800000`, so both starts reach the Finder
/// (docs/quadra-630.md).
#[test]
fn system_7_5_3_starts_the_lc_580_again_with_the_pram_it_left() {
    let Some(rom) = rom() else {
        return;
    };
    let (Ok(disk), Ok(cd)) = (
        mac_core::fixtures::read(repo(IICI_7_5_3)),
        mac_core::fixtures::read(repo(SYSTEM_7_5_3_CD)),
    ) else {
        return;
    };
    let dir = mac_core::fixtures::ScratchDir::new("lc580-pram");
    for from_cd in [false, true] {
        let what = if from_cd { "CD" } else { "disk" };
        let pram_file = dir.join(&format!("pram-{what}.bin"));
        let mut media = if from_cd { cd.clone() } else { disk.clone() };
        for start in 1..=2 {
            let mut m = Quadra630::new_lc580(rom.clone(), 8 << 20);
            m.set_clock_unix(1_000_000_000 + start * 3600);
            if let Ok(image) = std::fs::read(&pram_file) {
                m.set_pram(&image.try_into().expect("256 bytes"));
            }
            if from_cd {
                m.bus.scsi.attach_cdrom(3, media);
            } else {
                m.attach_scsi_disk(0, media);
            }
            let mut frames = 0;
            while !m.finder_running() && frames < 6000 {
                m.step_frame();
                frames += 1;
            }
            run(&mut m, 600);
            assert!(m.finder_running(), "{what}, start {start}: no Finder");
            assert!(
                m.fault().is_none() && !m.cpu.halted,
                "{what}, start {start}"
            );
            assert_eq!(
                m.g32(0xAF0) >> 16,
                0,
                "{what}, start {start}: a system error (DSErrCode)"
            );
            std::fs::write(&pram_file, m.pram()).expect("PRAM kept");
            media = if from_cd {
                cd.clone()
            } else {
                m.bus.scsi.disk_at(0).expect("the disk").to_vec()
            };
        }
    }
}
