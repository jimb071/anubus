//! The SE ROM's SCSI Manager against our 5380 + disk target (skipped without
//! the ROM). A synthetic disk has no driver, so the ROM won't boot it, but it
//! must select the target, read the driver descriptor map and complete every
//! bus phase cleanly.

use mac_classic::Mac68k;
use mac_core::Machine;
use std::path::PathBuf;

#[test]
fn rom_selects_scsi_disk_and_reads_driver_descriptor_map() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/MacSE_B2E362A8.rom");
    let Ok(rom) = mac_core::fixtures::read(path) else {
        return;
    };
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    let mut img = vec![0u8; 2 * 1024 * 1024];
    img[..4].copy_from_slice(&[0x45, 0x52, 0x02, 0x00]); // 'ER', 512-byte blocks
    m.attach_scsi_disk(0, img);
    for _ in 0..1300 {
        m.step_frame();
    }
    let cmds = &m.bus.scsi.commands;
    assert!(!cmds.is_empty(), "the ROM should talk to SCSI ID 0");
    // READ(6): block 0, one block.
    assert_eq!(cmds[0], vec![0x08, 0, 0, 0, 1, 0]);
    // No other IDs answered, so every command went to our one disk, and the
    // controller returned to bus free after each (the ROM kept going).
    assert!(m.cpu.cycles > 100_000_000);
}

/// The ROM accepts an image built by `mac_core::hda::build_hda`: it reads the
/// descriptor map and partition map, loads the driver partition, verifies
/// `pmBootCksum` and *runs the driver*. Our driver just leaves a marker in
/// low memory and returns.
#[test]
fn rom_runs_driver_from_built_hda() {
    use mac_cpu_68k::Bus;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../roms/MacSE_B2E362A8.rom");
    let Ok(rom) = mac_core::fixtures::read(path) else {
        return;
    };
    // MOVE.W #$BEEF,($0F00).W ; RTS
    let driver = [0x31, 0xFC, 0xBE, 0xEF, 0x0F, 0x00, 0x4E, 0x75];
    let image = mac_core::hda::blank_hda(&driver, 1);
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    m.attach_scsi_disk(0, image);
    for _ in 0..1300 {
        m.step_frame();
    }
    let cmds = &m.bus.scsi.commands;
    assert!(
        cmds.len() >= 4,
        "DDM, driver blocks and partition map were read: {cmds:?}"
    );
    assert_eq!(
        m.bus.read16(0x0F00),
        0xBEEF,
        "the ROM ran our driver partition"
    );
}
