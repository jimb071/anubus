//! Macintosh Quadra 950 against its own ROM (1 MB, checksum 3DC27823), on
//! the Quadra 900's board (`Quadra700::new_quadra950`). Skipped when the ROM
//! or a disk is absent and in debug builds.
//!
//! The ROM is the 700/900's with the 950 added: board ID `$10` (VIA1 port A
//! `$91`) picks its record, box flag 20 (Gestalt 26), where the 700/900 ROM
//! has box flag 18. The disks are private copies.

use mac_classic::quadra700::{Quadra700, QUADRA_950_HZ};
use mac_classic::Guest68k;
use mac_core::fixtures::ScratchDir;
use mac_core::Machine;
use mac_cpu_68k::Bus;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rom() -> Option<Vec<u8>> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    mac_core::fixtures::read(root().join("roms/68040/MacQuadra950_3DC27823.rom"))
        .ok()
        .filter(|r| r.len() == 0x10_0000 && r[..4] == [0x3D, 0xC2, 0x78, 0x23])
}

fn disk(name: &str) -> Option<Vec<u8>> {
    mac_core::fixtures::read(root().join("disks").join(name)).ok()
}

fn run(m: &mut Quadra700, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

fn app_name(m: &mut Quadra700) -> String {
    let n = usize::from(m.bus.read8(0x910));
    (0..n.min(31))
        .map(|i| char::from(m.bus.read8(0x911 + i as u32)))
        .collect()
}

fn to_finder(m: &mut Quadra700, what: &str) -> u64 {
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
    assert!(!m.cpu.halted && m.fault().is_none(), "{what}");
    run(m, 200);
    m.frames
}

/// System 7.0.1 from SCSI: the ROM takes the 950's record, the System
/// reports a Quadra 950 to Gestalt, the machine runs at 33 MHz, and the
/// keyboard, mouse and a floppy at the Finder work through the IOPs as on
/// the 900.
#[test]
fn system_7_0_1_starts_the_quadra_950_as_itself() {
    let (Some(rom), Some(hd), Some(fd)) = (
        rom(),
        disk("System_7.0.1.hda"),
        disk("System_7.0.1_Disk_Tools.img"),
    ) else {
        return;
    };
    let mut m = Quadra700::new_quadra950(rom, 16 << 20);
    assert!(m.is_quadra950() && m.is_quadra900());
    assert_eq!(m.hz(), QUADRA_950_HZ);
    m.attach_scsi_disk(0, hd);
    let at = to_finder(&mut m, "System 7.0.1");
    assert!(at < 1500, "Finder at frame {at}");
    assert_eq!(m.bus.read8(0xCB3), 20, "box flag: the Quadra 950");
    assert_eq!(m.bus.read8(0x12F), 4, "CPUFlag: a 68040");
    // The mouse and the keyboard, through the SWIM IOP's ADB.
    let pointer = |m: &mut Quadra700| (m.bus.read16(0x830), m.bus.read16(0x832));
    let before = pointer(&mut m);
    for _ in 0..30 {
        m.mouse_move(4, 3);
        m.step_frame();
    }
    run(&mut m, 30);
    assert_ne!(pointer(&mut m), before, "the pointer moved");
    m.key_event(0x00, true);
    run(&mut m, 10);
    assert_eq!(m.bus.read32(0x174) >> 24, 0x01, "A is down");
    m.key_event(0x00, false);
    run(&mut m, 10);
    // A floppy at the Finder mounts.
    assert!(m.insert_floppy_now(1, fd));
    let mut frames = 0;
    let mounted = |m: &mut Quadra700| m.mounted_volumes().iter().any(|v| v.0 == "Disk Tools");
    while !mounted(&mut m) && frames < 900 {
        m.step_frame();
        frames += 1;
    }
    assert!(mounted(&mut m), "{:?}", m.mounted_volumes());
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// System 7.5.3 (sparse image) to the Finder; a state saved there loads on
/// a new Quadra 950 and runs on, and a Quadra 900 (the 700/900 ROM)
/// refuses it.
#[test]
fn system_7_5_3_runs_on_the_quadra_950_and_its_state_loads() {
    let Some(rom) = rom() else { return };
    let src = root().join("disks/Quadra_2047MB_ID1.hda");
    if !mac_core::fixtures::exists(&src) {
        return;
    }
    let scratch = ScratchDir::new("q950-753");
    let path = scratch.path().join("disk.hda");
    mac_core::fixtures::copy(&src, &path).expect("a copy of the disk");
    let Ok(img) = mac_core::sparse::SparseImage::open(&path) else {
        mac_core::fixtures::skip("Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    };
    let mut m = Quadra700::new_quadra950(rom.clone(), 32 << 20);
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    to_finder(&mut m, "System 7.5.3");
    assert_eq!(m.bus.read8(0xCB3), 20);
    let state = m.save_state();
    let mut back = Quadra700::new_quadra950(rom, 32 << 20);
    back.load_state(&state).expect("the state loads");
    assert!(back.is_quadra950());
    assert_eq!(back.hz(), QUADRA_950_HZ);
    run(&mut back, 120);
    assert_eq!(app_name(&mut back), "Finder");
    assert!(!back.cpu.halted && back.fault().is_none());
    if let Ok(q900_rom) =
        mac_core::fixtures::read(root().join("roms/68040/Quadra700-900_420DBFF3.rom"))
    {
        let mut q900 = Quadra700::new_quadra900(q900_rom, 32 << 20);
        assert!(q900.load_state(&state).is_err(), "the 900 refuses it");
    }
}
