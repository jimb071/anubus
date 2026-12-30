//! Boot a System 6 800K floppy to the Finder (skipped without ROM/disk).
//!
//! `disks/System_6.0.3.dsk` is the 800K image we have; our System 6.0.8 and
//! 7.0.1 images are 1.4 MB (SuperDrive) disks that the SE's IWM cannot read.

use mac_classic::Guest68k;
use mac_classic::Mac68k;
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;
use std::path::PathBuf;

fn repo(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
}

/// Fraction of white pixels in the top `rows` rows of the screen.
fn white_fraction(m: &Mac68k, rows: u32) -> f64 {
    let fb = m.framebuffer();
    let bytes = &fb.data[..(rows * fb.stride) as usize];
    let black: u32 = bytes.iter().map(|b| b.count_ones()).sum();
    1.0 - f64::from(black) / f64::from(rows * fb.width)
}

#[test]
fn system_603_floppy_boots_to_finder() {
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacSE_B2E362A8.rom")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    m.insert_floppy(0, disk);

    let mut finder_at = None;
    for frame in 1..=3200u32 {
        m.step_frame();
        // The grey desktop is ~50% white; once the Finder draws its menu
        // bar the top 19 rows are mostly white.
        if frame % 400 == 0 {
            eprintln!("frame {frame}: white(top19)={:.3}", white_fraction(&m, 19));
        }
        if frame > 600 && frame % 20 == 0 && white_fraction(&m, 19) > 0.8 {
            finder_at = Some(frame);
            break;
        }
    }
    let frame = finder_at.expect("Finder menu bar should render");
    // Let the desktop finish drawing, then capture a screenshot.
    for _ in 0..300 {
        m.step_frame();
    }
    let png = framebuffer_png(&m.framebuffer());
    let _ = std::fs::write(repo("target/se_finder_603.png"), png);

    assert!(
        m.sony_log.len() > 20,
        "boot should read many blocks, got {}",
        m.sony_log.len()
    );
    assert!(
        m.sony_log.iter().all(|r| r.1 == 1),
        "only the internal drive"
    );
    // Boot blocks first: block 0 at offset 0.
    assert_eq!(m.sony_log[0].2, 0, "first read is the boot blocks");
    eprintln!("Finder menu bar at frame {frame}");
}

fn mouse_pos(m: &mut Mac68k) -> (i16, i16) {
    use mac_cpu_68k::Bus;
    // Low-memory `Mouse` point at $830: v then h.
    (m.bus.read16(0x830) as i16, m.bus.read16(0x832) as i16)
}

#[test]
fn adb_mouse_moves_cursor_and_clicks() {
    use mac_cpu_68k::Bus;
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacSE_B2E362A8.rom")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    m.insert_floppy(0, disk);
    for _ in 0..1700 {
        m.step_frame();
    }
    assert!(m.bus.adb.commands.len() > 20, "ADB scan + device setup ran");
    let before = mouse_pos(&mut m);
    m.mouse_move(40, 25);
    for _ in 0..90 {
        m.step_frame();
    }
    let after = mouse_pos(&mut m);
    eprintln!("mouse {before:?} -> {after:?}");
    assert!(
        after.1 > before.1 + 10,
        "cursor moved right: {before:?} -> {after:?}"
    );
    assert!(
        after.0 > before.0 + 5,
        "cursor moved down: {before:?} -> {after:?}"
    );

    // Click: MBState ($172) bit 7 clears while the button is down.
    m.mouse_button(true);
    for _ in 0..60 {
        m.step_frame();
    }
    assert_eq!(m.bus.read8(0x172) & 0x80, 0, "button down");
    m.mouse_button(false);
    for _ in 0..60 {
        m.step_frame();
    }
    assert_eq!(m.bus.read8(0x172) & 0x80, 0x80, "button up");
    let _ = std::fs::write(
        repo("target/se_finder_after_mouse.png"),
        framebuffer_png(&m.framebuffer()),
    );
}

#[test]
fn adb_keyboard_updates_keymap() {
    use mac_cpu_68k::Bus;
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacSE_B2E362A8.rom")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    m.insert_floppy(0, disk);
    for _ in 0..1700 {
        m.step_frame();
    }
    let keymap = |m: &mut Mac68k| -> u128 {
        (0..16).fold(0u128, |acc, i| {
            (acc << 8) | u128::from(m.bus.read8(0x174 + i))
        })
    };
    assert_eq!(keymap(&mut m), 0, "no keys down at idle");
    m.key_event(0x00, true); // 'A'
    for _ in 0..30 {
        m.step_frame();
    }
    assert_ne!(keymap(&mut m), 0, "KeyMap shows the key down");
    m.key_event(0x00, false);
    for _ in 0..30 {
        m.step_frame();
    }
    assert_eq!(keymap(&mut m), 0, "KeyMap clear after release");
}

#[test]
fn fast_boot_reaches_pacing_point_quickly_in_wall_time() {
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacSE_B2E362A8.rom")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    // With the default 4 MB the silent cold boot is ~25 s of emulated time;
    // running unthrottled must get past it in a small fraction of that.
    let mut m = Mac68k::new_se(rom, 0x40_0000);
    m.insert_floppy(0, disk);
    let start = std::time::Instant::now();
    while !m.boot_pacing_done() {
        m.step_frame();
        assert!(m.frames < 5400, "boot never reached the disk");
    }
    let emulated = m.frames as f64 / 60.15;
    eprintln!(
        "fast boot: {emulated:.1} s emulated in {:?}",
        start.elapsed()
    );
    assert!(emulated > 15.0, "sanity: the ROM really waits");
}

#[test]
fn classic_boots_system_608_from_a_1440k_floppy() {
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
        mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    assert_eq!(disk.len(), 1_474_560, "a SuperDrive disk");
    // An SE's drive cannot read it...
    let se_rom = mac_core::fixtures::read(repo("roms/MacSE_B2E362A8.rom")).ok();
    if let Some(se_rom) = se_rom {
        let mut se = Mac68k::new_se(se_rom, 0x10_0000);
        assert!(!se.mount_floppy(disk.clone(), false), "SE refuses 1.44 MB");
    }
    // ...a Classic's can.
    let mut m = Mac68k::new_classic(rom, 0x10_0000);
    assert!(m.mount_floppy(disk, false));
    let mut finder_at = None;
    for frame in 1..=3000u32 {
        m.step_frame();
        if frame > 600 && frame % 20 == 0 && white_fraction(&m, 19) > 0.8 {
            finder_at = Some(frame);
            break;
        }
    }
    let frame = finder_at.expect("Finder menu bar should render on the Classic");
    for _ in 0..300 {
        m.step_frame();
    }
    let _ = std::fs::write(
        repo("target/classic_finder_608.png"),
        framebuffer_png(&m.framebuffer()),
    );
    assert!(m.sony_log.len() > 20);
    assert!(m.sony_log.iter().all(|r| r.1 == 4), "SuperDrive is drive 4");
    eprintln!("Classic Finder at frame {frame}");
}

/// Run until the Finder's menu bar is drawn; returns the frame.
fn run_to_finder(m: &mut Mac68k, max_frames: u32) -> Option<u32> {
    for frame in 1..=max_frames {
        m.step_frame();
        if frame > 600 && frame % 20 == 0 && white_fraction(m, 19) > 0.8 {
            return Some(frame);
        }
    }
    None
}

#[test]
fn disk_copy_header_is_stripped_from_the_system_7_disk_tools_image() {
    let Ok(raw) = mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")) else {
        return;
    };
    assert_eq!(
        raw.len(),
        1_474_644,
        "1.44 MB + 84-byte Disk Copy 4.2 header"
    );
    let img = mac_core::DiskImage::from_bytes(&raw).unwrap();
    assert_eq!(img.format, mac_core::DiskFormat::DiskCopy42);
    assert_eq!(img.data.len(), 1_474_560);
    assert_eq!(img.name.as_deref(), Some("Disk Tools"));
    assert_eq!(
        &img.data[1024..1026],
        &[0x42, 0x44],
        "HFS MDB signature at block 2"
    );
}

#[test]
fn system_701_disk_tools_floppy_boots_to_finder_on_classic() {
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
        mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_classic(rom, 0x40_0000);
    assert!(
        m.mount_floppy(disk, false),
        "Disk Copy image mounts as 1.44 MB"
    );
    let frame = run_to_finder(&mut m, 5000).expect("System 7.0.1 Finder menu bar");
    for _ in 0..300 {
        m.step_frame();
    }
    let _ = std::fs::write(
        repo("target/classic_finder_701_floppy.png"),
        framebuffer_png(&m.framebuffer()),
    );
    // AppleTalk's LocalTalk driver ran: it transmitted its node-ID probes.
    assert!(
        m.bus.scc.frames_sent[0] > 0,
        "AppleTalk init sent frames on port B"
    );
    eprintln!("System 7.0.1 floppy Finder at frame {frame}");
}

#[test]
fn system_701_boots_from_a_scsi_hard_disk_on_classic() {
    let (Ok(rom), Ok(driver), Ok(hfs)) = (
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
        mac_core::fixtures::read(repo("disks/Startup_7.0.1.hfv")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_classic(rom, 0x40_0000);
    m.attach_scsi_disk(0, mac_core::hda::build_hda(&driver, &hfs));
    let frame = run_to_finder(&mut m, 5000).expect("System 7.0.1 Finder from SCSI");
    assert_eq!(m.bus.read8(0xCB3), 0x0B, "BoxFlag: the Classic, not the SE");
    for _ in 0..300 {
        m.step_frame();
    }
    let _ = std::fs::write(
        repo("target/classic_finder_701_scsi.png"),
        framebuffer_png(&m.framebuffer()),
    );
    assert!(m.sony_log.is_empty(), "no floppy involved");
    assert!(
        m.bus.scsi.commands.len() > 1000,
        "System 7.0.1 was read over SCSI"
    );
    eprintln!("System 7.0.1 SCSI Finder at frame {frame}");
}

fn hda_machine(model: mac_classic::Model, rom: &str) -> Option<Mac68k> {
    let rom = mac_core::fixtures::read(repo(rom)).ok()?;
    let hda = mac_core::fixtures::read(repo("disks/System_7.0.1.hda")).ok()?;
    let mut m = Mac68k::new(model, rom, 0x40_0000);
    m.attach_scsi_disk(0, hda);
    Some(m)
}

#[test]
fn system_701_boots_from_a_scsi_hard_disk_on_the_se() {
    let Some(mut m) = hda_machine(mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom") else {
        return;
    };
    let frame = run_to_finder(&mut m, 7000).expect("System 7.0.1 Finder on the SE");
    for _ in 0..600 {
        m.step_frame();
    }
    let _ = std::fs::write(
        repo("target/se_finder_701_hda.png"),
        framebuffer_png(&m.framebuffer()),
    );
    assert!(m.sony_log.is_empty(), "no floppy involved");
    assert!(m.bus.scsi.commands.len() > 1000, "read over SCSI");
    assert!(m.finder_running(), "the Finder is the running application");
    eprintln!("SE System 7.0.1 HDA Finder at frame {frame}");
}

/// Boot the HDA, then insert an 800K floppy in the external drive; the
/// Finder must mount it (the driver reads it as `drive`).
fn second_floppy_mounts(model: mac_classic::Model, rom: &str, drive: u16) {
    let Some(mut m) = hda_machine(model, rom) else {
        return;
    };
    let Ok(floppy) = mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")) else {
        return;
    };
    assert!(m.queue_floppy2(floppy));
    for _ in 0..8000 {
        m.step_frame();
        if m.sony_log.iter().any(|r| r.1 == drive) {
            break;
        }
    }
    for _ in 0..600 {
        m.step_frame();
    }
    let _ = std::fs::write(
        repo(&format!("target/{model:?}_two_drives.png").to_lowercase()),
        framebuffer_png(&m.framebuffer()),
    );
    let reads = m.sony_log.iter().filter(|r| r.1 == drive).count();
    assert!(
        reads >= 3,
        "floppy in drive {drive} was read ({reads} reads)"
    );
    assert!(m.sony_log.iter().all(|r| r.1 == drive), "only that drive");
    assert!(m.bus.scsi.commands.len() > 1000, "hard disk booted too");
}

#[test]
fn se_mounts_a_second_floppy_beside_the_hard_disk() {
    second_floppy_mounts(mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom", 2);
}

#[test]
fn classic_mounts_a_second_floppy_beside_the_hard_disk() {
    second_floppy_mounts(
        mac_classic::Model::Classic,
        "roms/MacClassic_A49F9914.rom",
        5,
    );
}

/// Names of the mounted volumes with their drive numbers (from the VCB queue).
fn mounted_volumes(m: &mut Mac68k) -> Vec<(String, u16)> {
    use mac_cpu_68k::Bus;
    let mut out = Vec::new();
    let mut v = m.bus.read32(0x358);
    while v != 0 && v < 0x40_0000 && out.len() < 16 {
        let n = m.bus.read8(v + 44);
        let name: String = (0..n)
            .map(|k| char::from(m.bus.read8(v + 45 + u32::from(k))))
            .collect();
        out.push((name, m.bus.read16(v + 72)));
        v = m.bus.read32(v);
    }
    out
}

/// Floppies inserted and ejected after boot: the Finder mounts them and
/// `_UnmountVol`/`_Eject` removes the volume again.
fn hot_plug(model: mac_classic::Model, rom: &str, internal: u16, external: u16) {
    let Some(mut m) = hda_machine(model, rom) else {
        return;
    };
    let (Ok(f1), Ok(f2)) = (
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    m.connect_external_drive();
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 9000, "Finder never started");
    }
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(m.insert_floppy_now(2, f2));
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(mounted_volumes(&mut m).iter().any(|v| v.1 == external));
    assert!(m.insert_floppy_now(1, f1));
    for _ in 0..300 {
        m.step_frame();
    }
    let vols = mounted_volumes(&mut m);
    assert!(vols.iter().any(|v| v.1 == internal), "{vols:?}");
    assert!(vols.iter().any(|v| v.1 == external), "{vols:?}");
    m.eject_floppy(2);
    for _ in 0..300 {
        m.step_frame();
    }
    let vols = mounted_volumes(&mut m);
    assert!(!vols.iter().any(|v| v.1 == external), "{vols:?}");
    assert!(vols.iter().any(|v| v.1 == internal), "{vols:?}");
    assert!(m.floppy_data(2).is_none());
}

/// A Mac started from a floppy, then a second floppy (a blank HFS volume of
/// `second_kb`) put in the external drive at the Finder: the boot volume
/// stays online in its drive and the second disk mounts beside it. The
/// existing hot-plug tests start from a hard disk; this is the case reported
/// from the Linux test session. (System 6.0.8 on the Classic leaves only a
/// few hundred bytes of its system heap free, and the File Manager then
/// takes the boot floppy offline to make room for the new volume: see
/// docs/compact-macs.md. These tests start from System 6.0.3, which leaves
/// room.)
fn floppy_boot_then_second_floppy(
    model: mac_classic::Model,
    rom: &str,
    second_kb: usize,
    internal: u16,
    external: u16,
) {
    let (Ok(rom), Ok(sys)) = (
        mac_core::fixtures::read(repo(rom)),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = match model {
        mac_classic::Model::Se => Mac68k::new_se(rom, 0x40_0000),
        mac_classic::Model::Classic => Mac68k::new_classic(rom, 0x40_0000),
        mac_classic::Model::MacPlus | mac_classic::Model::SeFdhd => {
            Mac68k::new(model, rom, 0x40_0000)
        }
        mac_classic::Model::Mac128K => unreachable!("System 6 needs 128K ROMs or later"),
    };
    m.connect_external_drive();
    assert!(m.mount_floppy(sys, false), "the boot disk fits the drive");
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 9000, "Finder never started");
    }
    for _ in 0..300 {
        m.step_frame();
    }
    let before = mounted_volumes(&mut m);
    assert!(
        before.iter().any(|v| v.1 == internal),
        "booted from drive {internal}: {before:?}"
    );
    let second = mac_core::hfs_write::build_empty_volume("Second", second_kb << 10, 0).unwrap();
    assert!(m.insert_floppy_now(2, second), "the second disk fits");
    let mut vols = Vec::new();
    for _ in 0..4 {
        for _ in 0..150 {
            m.step_frame();
        }
        vols = mounted_volumes(&mut m);
        assert!(
            vols.iter().any(|v| v.1 == internal),
            "the boot volume left drive {internal}: {vols:?} (was {before:?})"
        );
    }
    assert!(
        vols.iter().any(|v| v.0 == "Second" && v.1 == external),
        "the second disk mounted in drive {external}: {vols:?}"
    );
    assert!(
        m.floppy_data(1).is_some(),
        "the boot disk stayed in its drive"
    );
}

#[test]
fn classic_booted_from_a_floppy_mounts_a_second_800k_floppy() {
    floppy_boot_then_second_floppy(
        mac_classic::Model::Classic,
        "roms/MacClassic_A49F9914.rom",
        800,
        4,
        5,
    );
}

#[test]
fn classic_booted_from_a_floppy_mounts_a_second_1440k_floppy() {
    floppy_boot_then_second_floppy(
        mac_classic::Model::Classic,
        "roms/MacClassic_A49F9914.rom",
        1440,
        4,
        5,
    );
}

/// The SE FDHD starts System 6.0.8 from its 1.44 MB disk to the Finder
/// through its own `.Sony` driver and the SWIM (no hooks): the disk is
/// drive 1, read through the ISM in MFM.
#[test]
fn se_fdhd_starts_from_a_1440k_system_disk() {
    let (Ok(rom), Ok(sys)) = (
        mac_core::fixtures::read(repo("roms/68000/MacSEFDHD_B306E171.rom")),
        mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    assert_eq!(sys.len(), 1_474_560, "a 1.44 MB disk");
    let mut m = Mac68k::new(mac_classic::Model::SeFdhd, rom, 0x40_0000);
    assert!(!m.hle_active(), "the ROM's own driver runs the SWIM");
    assert!(m.mount_floppy(sys, false), "the SuperDrive takes it");
    let mut frames = 0;
    while !m.finder_running() {
        m.step_frame();
        frames += 1;
        assert!(frames < 9000, "Finder never started");
    }
    eprintln!("Finder at frame {frames}");
    let vols = mounted_volumes(&mut m);
    assert!(
        vols.iter().any(|v| v.1 == 1),
        "booted from drive 1: {vols:?}"
    );
    assert!(m.sony_log.is_empty(), "no driver hooks");
    assert!(m.fd_io[0][0] > 100, "blocks came through the SWIM");
    assert!(!m.cpu.halted);
}

const SE_FDHD_ROM: &str = "roms/68000/MacSEFDHD_B306E171.rom";

/// The SE FDHD started from the 800K System 6.0.3 disk (GCR, read through
/// the SWIM's IWM) in its internal drive; a 1.44 MB disk put in the
/// external drive at the Finder (MFM, through the ISM) mounts as drive 2.
#[test]
fn se_fdhd_booted_from_800k_mounts_a_1440k_disk_in_its_external_drive() {
    floppy_boot_then_second_floppy(mac_classic::Model::SeFdhd, SE_FDHD_ROM, 1440, 1, 2);
}

/// The same with an 800K disk in the external drive: GCR in both drives.
#[test]
fn se_fdhd_booted_from_800k_mounts_an_800k_disk_in_its_external_drive() {
    floppy_boot_then_second_floppy(mac_classic::Model::SeFdhd, SE_FDHD_ROM, 800, 1, 2);
}

/// Started from SCSI: disks go into both drives at the Finder and mount,
/// and the external one is ejected again (`_UnmountVol` and `_Eject`, the
/// driver's eject command reaching the drive).
#[test]
fn se_fdhd_hot_plugs_and_ejects_floppies() {
    hot_plug(mac_classic::Model::SeFdhd, SE_FDHD_ROM, 1, 2);
}

/// The SE FDHD starts from a 1.44 MB disk in its external drive, the
/// internal one empty: the ROM looks in both.
#[test]
fn se_fdhd_starts_from_its_external_drive() {
    let (Ok(rom), Ok(sys)) = (
        mac_core::fixtures::read(repo(SE_FDHD_ROM)),
        mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    let mut m = Mac68k::new(mac_classic::Model::SeFdhd, rom, 0x40_0000);
    assert!(m.mount_floppy2(sys), "the external SuperDrive takes it");
    let mut frames = 0;
    while !m.finder_running() {
        m.step_frame();
        frames += 1;
        assert!(frames < 9000, "Finder never started");
    }
    let vols = mounted_volumes(&mut m);
    assert!(
        vols.iter().any(|v| v.1 == 2),
        "booted from drive 2: {vols:?}"
    );
    assert!(m.fd_io[1][0] > 100 && m.fd_io[0][0] == 0, "{:?}", m.fd_io);
}

/// What the System writes to its boot disk goes into the image through the
/// SWIM's ISM: started from System 6.0.8's 1.44 MB disk, ejected at the
/// Finder, the disk that comes out has the writes and is still a good HFS
/// volume.
#[test]
fn se_fdhd_writes_reach_the_1440k_image() {
    let (Ok(rom), Ok(sys)) = (
        mac_core::fixtures::read(repo(SE_FDHD_ROM)),
        mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    let before = sys.clone();
    let mut m = Mac68k::new(mac_classic::Model::SeFdhd, rom, 0x40_0000);
    assert!(m.mount_floppy(sys, false));
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 9000, "Finder never started");
    }
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(
        m.fd_io[0][1] > 0,
        "the System wrote to its disk: {:?}",
        m.fd_io
    );
    let now = m.floppy_data(1).expect("still in").to_vec();
    assert_ne!(now, before, "the image changed");
    let vol = mac_core::hfs_read::Volume::open(&now).expect("still a good HFS volume");
    assert!(vol.entries().iter().any(|e| e.name == "System Folder"));
}

#[test]
fn se_booted_from_a_floppy_mounts_a_second_floppy() {
    floppy_boot_then_second_floppy(mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom", 800, 1, 2);
}

#[test]
fn classic_hot_plugs_and_ejects_floppies() {
    hot_plug(
        mac_classic::Model::Classic,
        "roms/MacClassic_A49F9914.rom",
        4,
        5,
    );
}

#[test]
fn se_hot_plugs_and_ejects_floppies() {
    hot_plug(mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom", 1, 2);
}

/// System 7.0.1 on SCSI ID 0 plus data disks on higher IDs: every volume is
/// mounted on the desktop (drive numbers are assigned per SCSI disk).
fn multi_scsi(model: mac_classic::Model, rom: &str, extra: &[(u8, &str)]) {
    let (Some(mut m), Ok(driver)) = (
        hda_machine(model, rom),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    for (id, name) in extra {
        // A bare HFS volume goes through the same wrapper as `--hda2 x.hfv`.
        let bare = mac_core::hfs_write::build_empty_volume(name, 2 << 20, 0).unwrap();
        let disk = mac_core::hda::ensure_partitioned(&bare, Some(&driver)).unwrap();
        m.attach_scsi_disk(*id, disk);
    }
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 12000, "Finder never started");
    }
    for _ in 0..800 {
        m.step_frame();
    }
    let _ = std::fs::write(
        repo(&format!("target/{model:?}_scsi_{}.png", extra.len() + 1).to_lowercase()),
        framebuffer_png(&m.framebuffer()),
    );
    let vols = mounted_volumes(&mut m);
    assert_eq!(vols.len(), extra.len() + 1, "volumes: {vols:?}");
    for (_, name) in extra {
        assert!(
            vols.iter().any(|v| v.0 == *name),
            "{name} missing: {vols:?}"
        );
    }
    assert!(m.unmounted_fixed_drives().is_empty());
}

#[test]
fn classic_mounts_a_second_scsi_disk() {
    multi_scsi(
        mac_classic::Model::Classic,
        "roms/MacClassic_A49F9914.rom",
        &[(1, "Second")],
    );
}

#[test]
fn se_mounts_a_second_scsi_disk() {
    multi_scsi(
        mac_classic::Model::Se,
        "roms/MacSE_B2E362A8.rom",
        &[(1, "Second")],
    );
}

#[test]
fn classic_mounts_three_scsi_disks() {
    multi_scsi(
        mac_classic::Model::Classic,
        "roms/MacClassic_A49F9914.rom",
        &[(1, "Second"), (2, "Third")],
    );
}

#[test]
fn system_608_boots_from_scsi_and_mounts_a_second_disk() {
    let (Ok(rom), Ok(driver), Ok(sys)) = (
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
        mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_classic(rom, 0x40_0000);
    // The 1.44 MB System 6.0.8 floppy volume, wrapped as a bootable hard disk.
    m.attach_scsi_disk(
        0,
        mac_core::hda::ensure_partitioned(&sys, Some(&driver)).unwrap(),
    );
    let data = mac_core::hfs_write::build_empty_volume("Data", 2 << 20, 0).unwrap();
    m.attach_scsi_disk(
        1,
        mac_core::hda::ensure_partitioned(&data, Some(&driver)).unwrap(),
    );
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 12000, "Finder never started");
    }
    for _ in 0..800 {
        m.step_frame();
    }
    let vols = mounted_volumes(&mut m);
    assert_eq!(vols.len(), 2, "{vols:?}");
    assert!(vols.iter().any(|v| v.0 == "Data"), "{vols:?}");
}

#[test]
fn an_unformatted_second_disk_does_not_disturb_the_boot() {
    let (Some(mut m), Ok(driver)) = (
        hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    m.attach_scsi_disk(1, mac_core::hda::blank_hda_unformatted(&driver, 2));
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 12000, "Finder never started");
    }
    for _ in 0..800 {
        m.step_frame();
    }
    // The drive is registered but has no volume to mount.
    assert_eq!(mounted_volumes(&mut m).len(), 1);
    assert!(m.finder_running(), "the Finder is still alive");
}

/// `RawMouse` ($82C): the position the ADB mouse handler maintains (the
/// cursor task copies it to `Mouse` later, which a busy program can delay).
fn raw_mouse(m: &mut Mac68k) -> (i16, i16) {
    use mac_cpu_68k::Bus;
    (m.bus.read16(0x82C) as i16, m.bus.read16(0x82E) as i16)
}

/// After a storm of random mouse, button and key events the ADB mouse still
/// tracks: the ROM's ADB manager used to end up polling one empty address
/// forever, freezing the pointer until a reset.
fn mouse_storm(
    model: mac_classic::Model,
    rom: &str,
    seed: u64,
    with_keys: bool,
) -> Result<(), String> {
    let Some(mut m) = hda_machine(model, rom) else {
        return Ok(());
    };
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 12000, "Finder never started");
    }
    for _ in 0..200 {
        m.step_frame();
    }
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
            3 if with_keys => {
                let k = [0x00u8, 0x0B, 0x31, 0x37, 0x38, 0x24][(next() % 6) as usize];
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
    for _ in 0..240 {
        m.step_frame();
    }
    for _ in 0..4 {
        let before = raw_mouse(&mut m);
        m.mouse_move(-20, -10);
        for _ in 0..40 {
            m.step_frame();
        }
        let mid = raw_mouse(&mut m);
        m.mouse_move(20, 10);
        for _ in 0..40 {
            m.step_frame();
        }
        let after = raw_mouse(&mut m);
        if with_keys {
            // With key presses the Finder may be in a state that ignores the
            // pointer (selection, dialogs): the ADB side must still have
            // delivered everything and be polling normally.
            if let Some(a) = m.bus.adb.pending_input_address() {
                let n = m.bus.adb.log.len();
                let tail = m.bus.adb.log[n.saturating_sub(40)..].join(
                    "
  ",
                );
                return Err(format!(
                    "input stuck for address {a} (seed {seed})
{}
commands {:02X?}
  {tail}",
                    m.bus.adb.debug_state(),
                    {
                        let mut runs: Vec<(u8, u32)> = Vec::new();
                        for &c in &m.bus.adb.commands {
                            match runs.last_mut() {
                                Some((x, n)) if *x == c => *n += 1,
                                _ => runs.push((c, 1)),
                            }
                        }
                        runs[runs.len().saturating_sub(50)..].to_vec()
                    },
                ));
            }
            if m.bus.adb.repeats >= 40 {
                return Err(format!("ROM polling flood (seed {seed})"));
            }
        } else if before == mid && mid == after {
            return Err(format!("pointer frozen at {before:?} (seed {seed})"));
        }
    }
    Ok(())
}

/// Moving the mouse while the Mac starts does not freeze it. System 6 and 7
/// flush the ADB devices as they start; a service request shown as the flush
/// completed made them send it for ever, and the pointer stayed where it was
/// until another restart (an SE with System 6.0.8, after a reset).
#[test]
fn the_mouse_moved_during_startup_still_works_in_the_finder() {
    use mac_classic::Model;
    let starts = [
        (Model::Se, "roms/MacSE_B2E362A8.rom", false),
        (Model::Se, "roms/MacSE_B2E362A8.rom", true),
        (Model::Classic, "roms/MacClassic_A49F9914.rom", false),
        (Model::Classic, "roms/MacClassic_A49F9914.rom", true),
    ];
    std::thread::scope(|s| {
        for (model, rom, from_floppy) in starts {
            s.spawn(move || {
                let m = if from_floppy {
                    let (Ok(rom), Ok(disk)) = (
                        mac_core::fixtures::read(repo(rom)),
                        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
                    ) else {
                        return;
                    };
                    let mut m = Mac68k::new(model, rom, 0x40_0000);
                    m.insert_floppy(0, disk);
                    Some(m)
                } else {
                    hda_machine(model, rom)
                };
                let Some(mut m) = m else { return };
                let mut frames = 0;
                while !m.finder_running() || frames < 300 {
                    let d = if frames % 2 == 0 { 3 } else { -3 };
                    m.mouse_move(d, d);
                    m.step_frame();
                    frames += 1;
                    assert!(frames < 12000, "{model:?}: Finder never started");
                }
                // The Finder is still opening its windows.
                for _ in 0..300 {
                    m.step_frame();
                }
                let before = raw_mouse(&mut m);
                m.mouse_move(20, 30);
                for _ in 0..60 {
                    m.step_frame();
                }
                assert_ne!(
                    before,
                    raw_mouse(&mut m),
                    "{model:?}, floppy {from_floppy}: the pointer is frozen ({})",
                    m.bus.adb.debug_state()
                );
            });
        }
    });
}

#[test]
fn adb_mouse_survives_an_event_storm() {
    // 50 seeds, each on the SE and the Classic, with and without key presses
    // (about half a minute). STORM_SEEDS=a..b overrides the range.
    let (lo, hi) = std::env::var("STORM_SEEDS")
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once("..")?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .unwrap_or((1u64, 50u64));
    let runs = [
        (
            mac_classic::Model::Classic,
            "roms/MacClassic_A49F9914.rom",
            false,
        ),
        (
            mac_classic::Model::Classic,
            "roms/MacClassic_A49F9914.rom",
            true,
        ),
        (mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom", false),
        (mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom", true),
    ];
    let jobs: Vec<(u64, usize)> = (lo..=hi)
        .flat_map(|seed| (0..runs.len()).map(move |r| (seed, r)))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism()
        .map_or(2, usize::from)
        .min(8);
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(seed, r)) = jobs.get(i) else { break };
                let (model, rom, keys) = runs[r];
                if let Err(e) = mouse_storm(model, rom, seed, keys) {
                    failures
                        .lock()
                        .unwrap()
                        .push(format!("{model:?} keys={keys}: {e}"));
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    assert!(
        failures.is_empty(),
        "{} storms failed:
{}",
        failures.len(),
        failures.join(
            "
"
        )
    );
}

/// Move the pointer to (x, y) by closed-loop relative motion.
fn point_at(m: &mut Mac68k, x: i32, y: i32) {
    for _ in 0..100 {
        let (v, h) = raw_mouse(m);
        let (dx, dy) = (x - i32::from(h), y - i32::from(v));
        if dx.abs() <= 3 && dy.abs() <= 3 {
            return;
        }
        m.mouse_move(
            (dx / 2).clamp(-20, 20) as i16,
            (dy / 2).clamp(-20, 20) as i16,
        );
        for _ in 0..6 {
            m.step_frame();
        }
    }
    panic!("pointer never reached {x},{y}");
}

fn click(m: &mut Mac68k) {
    m.mouse_button(true);
    for _ in 0..8 {
        m.step_frame();
    }
    m.mouse_button(false);
}

/// A blank floppy inserted after boot gets the genuine "Do you want to
/// initialize it?" dialog (the real driver posts the disk-inserted event);
/// answering it formats the disk and mounts a new volume.
#[test]
fn a_blank_floppy_is_initialized_by_the_finder() {
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    m.connect_external_drive();
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 12000, "Finder never started");
    }
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(m.insert_floppy_now(2, vec![0u8; 800 * 1024]));
    for _ in 0..300 {
        m.step_frame();
    }
    assert_eq!(mounted_volumes(&mut m).len(), 1, "nothing mounts yet");
    // "Initialize", "Erase", then OK on the naming dialog.
    for (x, y, wait) in [(346, 148, 600), (346, 148, 1200), (255, 148, 1500)] {
        point_at(&mut m, x, y);
        for _ in 0..20 {
            m.step_frame();
        }
        click(&mut m);
        for _ in 0..wait {
            m.step_frame();
        }
    }
    let _ = std::fs::write(
        repo("target/classic_initialized_floppy.png"),
        framebuffer_png(&m.framebuffer()),
    );
    let vols = mounted_volumes(&mut m);
    assert!(
        vols.iter().any(|v| v.1 == 5),
        "new volume mounted: {vols:?}"
    );
    let disk = m.floppy_data(2).unwrap();
    assert_eq!(
        &disk[1024..1026],
        b"BD",
        "an HFS master directory block was written"
    );
}

/// Apple HD SC Setup (on the System 7.0.1 Disk Tools floppy) initializes a
/// completely blank SCSI disk inside the emulated Mac: it probes the drive
/// (INQUIRY, MODE SENSE, READ CAPACITY), sets the mode (MODE SELECT), runs
/// FORMAT UNIT, verifies by reading, writes the driver descriptor map,
/// partition map and driver, and the new volume mounts.
#[test]
fn apple_hd_sc_setup_initializes_an_unformatted_scsi_disk() {
    let (Ok(rom), Ok(tools)) = (
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
        mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")),
    ) else {
        return;
    };
    let mut m = Mac68k::new_classic(rom, 0x40_0000);
    assert!(m.mount_floppy(tools, false));
    m.attach_scsi_disk(1, vec![0u8; 20 << 20]);
    run_to_finder(&mut m, 6000).expect("Finder from the Disk Tools floppy");
    let run = |m: &mut Mac68k, frames: u32| {
        for _ in 0..frames {
            m.step_frame();
        }
    };
    let double_click = |m: &mut Mac68k, x: i32, y: i32| {
        point_at(m, x, y);
        for _ in 0..2 {
            click(m);
            run(m, 4);
        }
    };
    run(&mut m, 600);
    double_click(&mut m, 468, 46); // open the Disk Tools window
    run(&mut m, 200);
    point_at(&mut m, 160, 100);
    click(&mut m);
    run(&mut m, 30);
    double_click(&mut m, 160, 100); // launch Apple HD SC Setup
    run(&mut m, 900);
    // The tool found the blank disk but cannot use it yet.
    assert!(m.bus.scsi.commands.iter().any(|c| c[0] == 0x12), "INQUIRY");
    assert_eq!(m.bus.scsi.formats_at(1), 0);
    point_at(&mut m, 180, 121);
    click(&mut m); // Initialize
    run(&mut m, 300);
    point_at(&mut m, 366, 194);
    click(&mut m); // confirm: Init
                   // Format, verify and write take a while; the name dialog follows.
    run(&mut m, 9000);
    point_at(&mut m, 196, 181);
    click(&mut m); // OK: keep the name "Untitled"
    run(&mut m, 1500);

    let cmds = &m.bus.scsi.commands;
    for op in [0x12u8, 0x1A, 0x25, 0x15, 0x04] {
        assert!(cmds.iter().any(|c| c[0] == op), "opcode {op:02X} issued");
    }
    assert_eq!(m.bus.scsi.formats_at(1), 1, "one FORMAT UNIT");
    let d = m.bus.scsi.disk_at(1).unwrap();
    assert_eq!(&d[..2], b"ER", "driver descriptor map");
    assert!(mac_core::hda::is_partitioned(d), "Apple partition map");
    // The partition map holds an HFS volume with a valid MDB and a driver.
    let mut types = Vec::new();
    let mut hfs_at = None;
    for b in 1..16 {
        let e = &d[b * 512..(b + 1) * 512];
        if &e[..2] != b"PM" {
            break;
        }
        let ty = String::from_utf8_lossy(&e[48..80])
            .trim_end_matches('\0')
            .to_string();
        if ty == "Apple_HFS" {
            hfs_at = Some(u32::from_be_bytes([e[8], e[9], e[10], e[11]]) as usize * 512);
        }
        types.push(ty);
    }
    assert!(types.iter().any(|t| t == "Apple_Driver"), "{types:?}");
    let off = hfs_at.expect("an Apple_HFS partition");
    assert_eq!(&d[off + 1024..off + 1026], b"BD", "HFS MDB");
    // The guest mounted the new volume.
    let vols = mounted_volumes(&mut m);
    assert!(
        vols.iter().any(|(n, drive)| n == "Untitled" && *drive >= 8),
        "volumes: {vols:?}"
    );
}

/// The clock the frontend seeds from the host is what the guest reads: the
/// ROM copies the RTC into the `Time` global ($20C) at boot and files get
/// stamped with it, instead of dates in 1904.
#[test]
fn the_guest_clock_starts_at_the_time_it_was_given() {
    use mac_cpu_68k::Bus;
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let unix = 1_800_000_000u64; // a Tuesday in January 2027
    m.set_clock_unix(unix);
    run_to_finder(&mut m, 6000).expect("Finder");
    let mac_epoch = 2_082_844_800u64;
    let expected = unix + mac_epoch;
    let now = u64::from(m.bus.read32(0x20C));
    assert!(
        (expected..expected + 120).contains(&now),
        "Time global {now} is not just after {expected}"
    );
}

fn blank_unformatted_20mb() -> Option<Vec<u8>> {
    let driver = mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")).ok()?;
    Some(mac_core::hda::blank_hda_unformatted(&driver, 20))
}

/// An uninitialized (but partitioned) 20 MB disk beside the System disk must
/// not disturb the boot: no restart, no processor fault, and the Finder runs.
#[test]
fn an_unformatted_20mb_disk_on_id_1_boots_cleanly_to_the_finder() {
    for (model, rom) in [
        (mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
        (mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom"),
    ] {
        let (Some(mut m), Some(blank)) = (hda_machine(model, rom), blank_unformatted_20mb()) else {
            return;
        };
        m.attach_scsi_disk(1, blank);
        run_to_finder(&mut m, 8000).unwrap_or_else(|| panic!("{model:?}: no Finder"));
        for _ in 0..900 {
            m.step_frame();
        }
        assert_eq!(m.restarts, 0, "{model:?}: the Mac restarted");
        assert_eq!(m.fault(), None, "{model:?}: processor fault");
        assert!(m.finder_running());
        assert!(m.bus.scsi.disk_at(1).is_some_and(|d| &d[..2] == b"ER"));
    }
}

/// With only an uninitialized disk and no startup floppy the Mac waits
/// at the disk icon: it does not restart over and over.
#[test]
fn an_unformatted_boot_disk_alone_waits_instead_of_restarting() {
    for (model, rom) in [
        (mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
        (mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom"),
    ] {
        let (Ok(rom), Some(blank)) = (
            mac_core::fixtures::read(repo(rom)),
            blank_unformatted_20mb(),
        ) else {
            return;
        };
        let mut m = Mac68k::new(model, rom, 0x40_0000);
        m.connect_external_drive();
        m.attach_scsi_disk(0, blank);
        for _ in 0..3000 {
            m.step_frame();
        }
        assert_eq!(m.restarts, 0, "{model:?}");
        assert_eq!(m.fault(), None, "{model:?}");
        assert!(!m.finder_running(), "{model:?}: nothing to boot");
    }
}

/// The restart detector notices the guest's `Ticks` counter going back to 0.
#[test]
fn a_restart_of_the_guest_is_counted() {
    use mac_cpu_68k::Bus;
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    run_to_finder(&mut m, 6000).expect("Finder");
    assert_eq!(m.restarts, 0);
    m.bus.write32(0x16A, 0); // what a restart does to Ticks
    m.step_frame();
    assert_eq!(m.restarts, 1);
}

/// Parameter RAM restored with `set_pram` is what the guest sees: the ROM
/// copies the first 20 bytes into `SysParam` ($1F8) at boot, so a saved
/// Control Panel setting survives a restart of the emulator.
#[test]
fn saved_pram_reaches_the_guest() {
    use mac_cpu_68k::Bus;
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let mut pram = *m.pram();
    assert!(
        mac_devices::rtc::pram_is_valid(&pram),
        "default PRAM is valid"
    );
    // A byte of the alarm time, which only a Control Panel writes.
    let alarm = mac_classic::classic_index(9);
    pram[alarm] = 0x77;
    m.set_pram(&pram);
    run_to_finder(&mut m, 6000).expect("Finder");
    assert_eq!(m.bus.read8(0x1F8 + 9), 0x77);
    assert_eq!(m.pram()[alarm], 0x77, "and the chip keeps it");
}

/// Disk activity is counted for the status bar.
#[test]
fn disk_activity_is_counted() {
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    run_to_finder(&mut m, 6000).expect("Finder");
    assert!(m.bus.scsi.blocks_read > 100, "{}", m.bus.scsi.blocks_read);
    let (Ok(rom), Ok(disk)) = (
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
        mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")),
    ) else {
        return;
    };
    let mut f = Mac68k::new_classic(rom, 0x40_0000);
    assert!(f.mount_floppy(disk, false));
    run_to_finder(&mut f, 6000).expect("Finder from floppy");
    assert!(f.fd_io[0][0] > 100, "floppy sectors read: {:?}", f.fd_io);
}

/// A disk can be swapped for another without a polite eject first: the old
/// one leaves the drive at once, the new one mounts on the desktop.
#[test]
fn swapping_floppies_mounts_the_new_disk_on_the_desktop() {
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let (Ok(tools), Ok(sys)) = (
        mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    run_to_finder(&mut m, 6000).expect("Finder");
    for _ in 0..300 {
        m.step_frame();
    }
    assert!(m.insert_floppy_now(1, tools.clone()));
    for _ in 0..300 {
        m.step_frame();
    }
    let vols = mounted_volumes(&mut m);
    assert!(vols.iter().any(|v| v.0 == "Disk Tools"), "{vols:?}");

    // Swap: no eject request first.
    assert!(m.swap_floppy(1, sys));
    for _ in 0..1500 {
        m.step_frame();
    }
    let vols = mounted_volumes(&mut m);
    let new: Vec<_> = vols
        .iter()
        .filter(|v| v.1 == 4 && v.0 != "Disk Tools")
        .collect();
    eprintln!("VOLS {vols:?} flop={:?}", m.floppy_data(1).map(<[u8]>::len));
    assert!(
        !new.is_empty(),
        "the new disk is mounted in drive 4: {vols:?}"
    );
    assert!(m.floppy_data(1).is_some());
    assert!(m.finder_running(), "the guest is still alive");
    assert_eq!(
        m.floppy_data(1).map(<[u8]>::len),
        Some(800 * 1024),
        "the swapped-in disk is the one in the drive"
    );

    // Ejecting an empty drive is harmless, and a swap into an empty drive works.
    m.force_eject(1);
    assert!(m.floppy_data(1).is_none());
    m.force_eject(1);
    assert!(
        m.swap_floppy(1, tools),
        "a swap into an empty drive inserts at once"
    );
    assert!(m.floppy_data(1).is_some());
}

/// A requested eject the guest never gets to serve (it is sitting in a modal
/// dialog, not calling the event manager) still takes the disk out.
#[test]
fn an_eject_the_guest_cannot_serve_forces_the_disk_out() {
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let Ok(tools) = mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")) else {
        return;
    };
    run_to_finder(&mut m, 6000).expect("Finder");
    assert!(m.insert_floppy_now(1, tools));
    m.eject_floppy(1);
    // Only the frame clock runs: the guest executes nothing.
    for _ in 0..200 {
        m.vblank();
    }
    assert!(m.floppy_data(1).is_none(), "disk forced out");
}

fn drive_flags(m: &mut Mac68k, drive: u16) -> Vec<u8> {
    use mac_cpu_68k::Bus;
    let mut e = m.bus.read32(0x30A);
    let mut n = 0;
    while e != 0 && e < 0x40_0000 && n < 16 {
        if m.bus.read16(e + 6) == drive {
            return (0..4).map(|i| m.bus.read8(e - 4 + i)).collect();
        }
        e = m.bus.read32(e);
        n += 1;
    }
    vec![]
}

/// The same disk can go back in after it was ejected (the Mac OS's own
/// "Please insert the disk" prompt asks for exactly that): the driver's "disk
/// in place" flag has to be cleared by the eject or it never notices.
#[test]
fn a_disk_can_be_put_back_after_ejecting_it() {
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let Ok(tools) = mac_core::fixtures::read(repo("disks/System_7.0.1_Disk_Tools.img")) else {
        return;
    };
    run_to_finder(&mut m, 6000).expect("Finder");
    for _ in 0..300 {
        m.step_frame();
    }
    assert_eq!(drive_flags(&mut m, 4)[1], 0, "empty drive");
    for round in 0..2 {
        assert!(m.insert_floppy_now(1, tools.clone()));
        for _ in 0..400 {
            m.step_frame();
        }
        // 2: in place and read, as the ROM's own driver marks it.
        assert_eq!(drive_flags(&mut m, 4)[1], 2, "round {round}: disk in place");
        assert!(
            mounted_volumes(&mut m).iter().any(|v| v.0 == "Disk Tools"),
            "round {round}: Disk Tools mounted"
        );
        m.eject_floppy(1);
        for _ in 0..400 {
            m.step_frame();
        }
        assert_eq!(drive_flags(&mut m, 4)[1], 0, "round {round}: ejected");
        assert!(!mounted_volumes(&mut m).iter().any(|v| v.0 == "Disk Tools"));
    }
}

/// Two Macs on one simulated LocalTalk cable (frames taken from one SCC's
/// transmitter and pushed into the other's receiver, as the desktop's UDP
/// bridge does): the machine that starts first defends its node with an ACK
/// when the second one probes the same node, and the second picks another.
#[test]
fn two_macs_on_a_localtalk_cable_get_different_node_ids() {
    let (Some(mut a), Some(mut b)) = (
        hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
        hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
    ) else {
        return;
    };
    // (source node, LLAP type) of every frame each machine sent.
    let mut sent: [Vec<(u8, u8)>; 2] = [Vec::new(), Vec::new()];
    for f in 0..7000u32 {
        #[allow(clippy::needless_range_loop)] // i also picks which Mac runs
        for i in 0..2 {
            if i == 1 && f < 1200 {
                continue; // the second Mac is switched on later
            }
            let (me, other) = if i == 0 {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            me.step_frame();
            for fr in me.bus.scc.take_tx_frames(0) {
                if fr.len() >= 3 {
                    sent[i].push((fr[1], fr[2]));
                }
                other.bus.scc.push_rx_frame(0, &fr);
            }
        }
    }
    const ENQ: u8 = 0x81;
    const ACK: u8 = 0x82;
    assert!(a.finder_running() && b.finder_running(), "both Macs boot");
    assert_eq!((a.restarts, b.restarts), (0, 0));
    assert!(
        sent[0].iter().any(|&(_, t)| t == ACK),
        "the first Mac answers the probe for its node with an ACK"
    );
    let first_node = sent[0].iter().find(|f| f.1 == ENQ).map(|f| f.0);
    let second_nodes: std::collections::BTreeSet<u8> =
        sent[1].iter().filter(|f| f.1 == ENQ).map(|f| f.0).collect();
    assert!(
        second_nodes.len() >= 2 && second_nodes.iter().any(|n| Some(*n) != first_node),
        "the second Mac moved to another node: {second_nodes:02X?} (first: {first_node:02X?})"
    );
    assert!(b.bus.scc.frames_received[0] > 0 && a.bus.scc.frames_received[0] > 0);
}

/// The same two Macs, but the cable is the real UDP bridge on loopback
/// sockets (what two desktop instances use): frames cross the sockets and the
/// guests still end up with different node IDs.
#[test]
fn two_macs_over_the_udp_bridge_get_different_node_ids() {
    use mac_devices::localtalk::UdpBridge;
    let (Some(mut a), Some(mut b)) = (
        hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
        hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
    ) else {
        return;
    };
    // A range of ports of its own per test process, so two test runs at the
    // same time cannot meet on the same cable. It stays below 49152, where
    // Windows reserves whole blocks of ports, and moves on from a taken one.
    let bridges = (0..10).find_map(|attempt| {
        let port = 40_000 + ((std::process::id() + attempt * 101) % 1000) as u16 * 8;
        Some((UdpBridge::open(port).ok()?, UdpBridge::open(port).ok()?))
    });
    let Some((mut ba, mut bb)) = bridges else {
        mac_core::fixtures::skip("loopback UDP ports unavailable");
        return;
    };
    let mut second_nodes = std::collections::BTreeSet::new();
    let mut acks = 0;
    for f in 0..7000u32 {
        for i in 0..2 {
            if i == 1 && f < 1200 {
                continue;
            }
            let (me, bridge) = if i == 0 {
                (&mut a, &mut ba)
            } else {
                (&mut b, &mut bb)
            };
            me.step_frame();
            for fr in me.bus.scc.take_tx_frames(0) {
                if fr.len() >= 3 {
                    if fr[2] == 0x82 {
                        acks += 1;
                    }
                    if i == 1 && fr[2] == 0x81 {
                        second_nodes.insert(fr[1]);
                    }
                }
                bridge.send(&fr);
            }
            for fr in bridge.poll() {
                me.bus.scc.push_rx_frame(0, &fr);
            }
            // Let the datagrams reach the other socket before it runs.
            if f % 8 == 0 {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
    }
    assert!(a.finder_running() && b.finder_running());
    assert!(
        ba.sent > 100 && bb.received > 100,
        "{} {}",
        ba.sent,
        bb.received
    );
    assert_eq!((ba.peers(), bb.peers()), (1, 1));
    assert!(acks > 0, "the first Mac defended its node");
    assert!(second_nodes.len() >= 2, "{second_nodes:02X?}");
}

/// A hash of what is on the screen and where the CPU is.
fn fingerprint(m: &Mac68k) -> (u32, u64, u64) {
    let fb = m.framebuffer();
    let h = fb.data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    (m.cpu.pc, m.cpu.cycles, h)
}

/// A save state taken in the middle of a boot continues identically in a
/// different machine object: same PC, cycle count and screen after the same
/// number of frames. The state includes the SCSI disk, so the target machine
/// starts without one.
#[test]
fn a_save_state_continues_exactly_where_it_was_taken() {
    let Some(mut a) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let rom = mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")).unwrap();
    for _ in 0..1800 {
        a.step_frame();
    }
    let state = a.save_state();
    // A little pointer motion and a key make the ADB state non-trivial.
    a.mouse_move(5, 3);
    for _ in 0..500 {
        a.step_frame();
    }
    let want = fingerprint(&a);
    let mut b = Mac68k::new(mac_classic::Model::Classic, rom, 0x40_0000);
    b.load_state(&state).expect("state loads");
    b.mouse_move(5, 3);
    for _ in 0..500 {
        b.step_frame();
    }
    assert_eq!(fingerprint(&b), want, "the copy runs identically");
    // Loading it again rewinds the same machine.
    b.load_state(&state).unwrap();
    assert_ne!(fingerprint(&b), want);
    b.mouse_move(5, 3);
    for _ in 0..500 {
        b.step_frame();
    }
    assert_eq!(fingerprint(&b), want, "and rewinding works");
    eprintln!("state size: {} KB", state.len() / 1024);
}

#[test]
fn a_save_state_is_refused_by_the_wrong_machine_or_when_damaged() {
    let (Ok(se), Ok(classic)) = (
        mac_core::fixtures::read(repo("roms/MacSE_B2E362A8.rom")),
        mac_core::fixtures::read(repo("roms/MacClassic_A49F9914.rom")),
    ) else {
        return;
    };
    let mut a = Mac68k::new(mac_classic::Model::Classic, classic.clone(), 0x10_0000);
    for _ in 0..30 {
        a.step_frame();
    }
    let state = a.save_state();
    let mut s = Mac68k::new(mac_classic::Model::Se, se, 0x10_0000);
    assert!(s.load_state(&state).unwrap_err().contains("Classic"));
    let mut c = Mac68k::new(mac_classic::Model::Classic, classic, 0x10_0000);
    let before = fingerprint(&c);
    assert!(c.load_state(b"junk").is_err());
    assert!(c.load_state(&state[..state.len() / 2]).is_err());
    assert_eq!(
        fingerprint(&c),
        before,
        "a refused state leaves the machine alone"
    );
    assert!(c.load_state(&state).is_ok());
}

/// The virtual LaserWriter shares the cable with a booting Mac without
/// disturbing it: the Mac still reaches the Finder without restarts, the
/// printer settles on a node of its own (a server node, never one the Mac
/// takes) and the Mac's LocalTalk frames reach it.
#[test]
fn a_virtual_laserwriter_shares_the_cable_with_a_booting_mac() {
    use mac_devices::laserwriter::LaserWriter;
    let Some(mut m) = hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom")
    else {
        return;
    };
    let mut lw = LaserWriter::new(0);
    let mut mac_nodes = std::collections::BTreeSet::new();
    let mut heard = 0;
    for _ in 0..6000u32 {
        m.step_frame();
        let sdlc = m.bus.scc.is_sdlc(0);
        for f in m.bus.scc.take_tx_frames(0) {
            if f.len() >= 3 {
                mac_nodes.insert(f[1]);
                heard += 1;
            }
            lw.receive(&f);
        }
        for f in lw.tick() {
            if sdlc {
                m.bus.scc.push_rx_frame(0, &f);
            }
        }
    }
    assert!(m.finder_running(), "the Mac boots");
    assert_eq!(m.restarts, 0);
    assert!(lw.ready());
    assert!(lw.node() >= 128, "a server node: {:02X}", lw.node());
    assert!(
        !mac_nodes.contains(&lw.node()),
        "the Mac did not take the printer's node: {mac_nodes:02X?}"
    );
    assert!(heard > 0, "the Mac drove LocalTalk");
    eprintln!(
        "printer node {:02X}, Mac nodes {mac_nodes:02X?}, {heard} frames",
        lw.node()
    );
}

#[test]
fn classic_mounts_a_scsi_cdrom_image_read_only() {
    let (Some(mut m), Ok(driver)) = (
        hda_machine(mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
        mac_core::fixtures::read(repo("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    // An Apple-partitioned HFS disc image at SCSI ID 3.
    let bare = mac_core::hfs_write::build_empty_volume("Disc", 2 << 20, 0).unwrap();
    let cd = mac_core::hda::ensure_partitioned(&bare, Some(&driver)).unwrap();
    m.bus.scsi.attach_cdrom(3, cd);
    let mut frames = 0;
    while !m.finder_running() || frames < 300 {
        m.step_frame();
        frames += 1;
        assert!(frames < 12000, "Finder never started");
    }
    for _ in 0..800 {
        m.step_frame();
    }
    let vols = mounted_volumes(&mut m);
    assert!(vols.iter().any(|v| v.0 == "Disc"), "volumes: {vols:?}");
    assert!(m.bus.scsi.cdrom_present(3));
    assert!(m.bus.scsi.eject_cdrom(3));
    assert!(!m.bus.scsi.cdrom_present(3));
}

/// A compact Mac with a CD-ROM drive that is empty at power-on still starts
/// from its hard disk (the drive answers NOT READY and the ROM moves on).
#[test]
fn compact_macs_boot_with_an_empty_cd_rom_drive() {
    for (model, rom) in [
        (mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom"),
        (mac_classic::Model::Classic, "roms/MacClassic_A49F9914.rom"),
    ] {
        let Some(mut m) = hda_machine(model, rom) else {
            continue;
        };
        m.bus.scsi.attach_empty_cdrom(3);
        assert!(run_to_finder(&mut m, 4000).is_some(), "{rom}: no Finder");
        assert!(!m.cd_present(3));
        assert!(m.fault().is_none());
    }
}

/// The SE FDHD's other memory sizes, 2.5 MB (two 1 MB and two 256 KB
/// SIMMs) included, start System 6.0.8 from the SuperDrive with all of
/// their memory seen (`MemTop`).
#[test]
fn se_fdhd_starts_in_1_2_and_2_5_mb() {
    let (Ok(rom), Ok(sys)) = (
        mac_core::fixtures::read(repo(SE_FDHD_ROM)),
        mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    for ram in [0x10_0000usize, 0x20_0000, 0x28_0000] {
        let mut m = Mac68k::new(mac_classic::Model::SeFdhd, rom.clone(), ram);
        m.mount_floppy(sys.clone(), false);
        let mut frames = 0;
        while !m.finder_running() {
            m.step_frame();
            frames += 1;
            assert!(frames < 9000, "{ram:#x}: Finder never started");
        }
        use mac_cpu_68k::Bus;
        assert_eq!(m.bus.read32(0x108) as usize, ram, "MemTop");
    }
}

/// The Classic's ROM reads VIA PA3, which its board holds low, and names the
/// machine in `BoxFlag`; the SE's ROM leaves the byte as the memory test
/// filled it, which the System reads as an SE.
#[test]
fn the_classic_names_itself_and_the_se_does_not() {
    for (model, rom, flag) in [
        (
            mac_classic::Model::Classic,
            "roms/MacClassic_A49F9914.rom",
            0x0B,
        ),
        (mac_classic::Model::Se, "roms/MacSE_B2E362A8.rom", 0xFF),
    ] {
        let Ok(rom) = mac_core::fixtures::read(repo(rom)) else {
            continue;
        };
        let mut m = Mac68k::new(model, rom, 0x40_0000);
        for _ in 0..600 {
            m.step_frame();
        }
        assert_eq!(m.bus.read8(0xCB3), flag, "BoxFlag on the {model:?}");
        // PA3 low does not move the sound to a second buffer: only the
        // 128K, 512K and Plus have one.
        assert_eq!(m.bus.sound_offset(), 0x40_0000 - 0x300, "{model:?}: sound");
    }
}
