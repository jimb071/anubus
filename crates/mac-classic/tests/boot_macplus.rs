//! The Macintosh Plus: System 6.0.3 from an 800K floppy, System 7.0.1
//! from a SCSI hard disk with the M0110A keyboard and the quadrature mouse
//! driven as hardware, a floppy mounted beside it, a save state restored
//! into a fresh machine, and the first two ROMs. The disks are read into
//! memory, never written. Release builds only.

use mac_classic::{Guest68k, Mac68k, Model};
use mac_core::image::framebuffer_png;
use mac_core::Machine;
use mac_cpu_68k::Bus;
use std::path::PathBuf;

fn repo(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
}

const PLUS_V3: &str = "roms/68000/MacPlus_v3_4D1F8172.rom";

/// A Plus with `ram_kb` of memory and `rom`, both drives connected.
fn plus(rom: Vec<u8>, ram_kb: usize) -> Mac68k {
    let mut m = Mac68k::new(Model::MacPlus, rom, ram_kb * 1024);
    m.set_clock_unix(536_457_600); // 1987-01-01
    m.connect_external_drive();
    m
}

fn release_only() -> bool {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("the Plus boot tests run in release builds");
        return false;
    }
    true
}

/// Run until the Finder is the running application; the frame it was seen.
fn run_to_finder(m: &mut Mac68k, max_frames: u32) -> Option<u32> {
    for frame in 1..=max_frames {
        m.step_frame();
        assert!(m.fault().is_none(), "halted at frame {frame}");
        if m.finder_running() {
            return Some(frame);
        }
    }
    None
}

fn frames(m: &mut Mac68k, n: u32) {
    for _ in 0..n {
        m.step_frame();
    }
}

/// The key codes whose bits are set in the Toolbox's `KeyMap` ($174).
fn keymap(m: &mut Mac68k) -> Vec<u8> {
    (0u8..128)
        .filter(|&k| m.bus.read8(0x174 + u32::from(k >> 3)) & (1 << (k & 7)) != 0)
        .collect()
}

/// The Toolbox's raw pointer position (`RawMouse`, $82C): (v, h).
fn raw_mouse(m: &mut Mac68k) -> (i16, i16) {
    (m.bus.read16(0x82C) as i16, m.bus.read16(0x82E) as i16)
}

/// System 6.0.3 from the internal drive in 1 MB: the boot beep plays,
/// the screen sits at the top of RAM less $5900, and only the internal
/// drive is read.
fn floppy_boot(rom: Vec<u8>) -> Mac68k {
    let disk = mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")).expect("checked");
    let mut m = plus(rom, 1024);
    assert!(m.mount_floppy(disk, false), "an 800K disk fits the drive");
    // The boot beep, from the sound buffer at the top of RAM.
    let mut audio = Vec::new();
    for _ in 0..120 {
        m.step_frame();
        m.drain_audio(&mut audio);
    }
    let peak = audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    eprintln!("boot beep peak {peak}");
    assert!(peak > 4000, "the boot beep (peak {peak})");
    let frame = 120 + run_to_finder(&mut m, 3000).expect("the Finder from the floppy");
    eprintln!("System 6.0.3 Finder at frame {frame}");
    assert!(m.sony_log.len() > 20, "the boot read the floppy");
    assert!(m.sony_log.iter().all(|r| r.1 == 1), "the internal drive");
    assert_eq!(
        m.bus.read32(0x824) & 0xFF_FFFF,
        0x10_0000 - 0x5900,
        "ScrnBase"
    );
    m
}

#[test]
fn system_603_boots_from_a_floppy_in_1_mb() {
    if !release_only() || !mac_core::fixtures::exists(repo("disks/System_6.0.3.dsk")) {
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(repo(PLUS_V3)) else {
        return;
    };
    let m = floppy_boot(rom);
    let _ = std::fs::write(
        repo("target/macplus_finder_603.png"),
        framebuffer_png(&m.framebuffer()),
    );
}

/// The Plus's first two ROMs, found in the ROM collection by content.
#[test]
fn the_v1_and_v2_roms_boot_system_603() {
    if !release_only() || !mac_core::fixtures::exists(repo("disks/System_6.0.3.dsk")) {
        return;
    }
    let dir = mac_core::fixtures::locate(repo("roms/Macintosh/ROM"));
    let found = mac_core::rom_db::scan_dir(&dir);
    for header in [0x4D1E_EEE1, 0x4D1E_EAE1] {
        let Some(path) = found
            .iter()
            .find(|r| r.header == Some(header))
            .and_then(|r| r.path.clone())
        else {
            mac_core::fixtures::skip(&format!(
                "missing the Plus ROM {header:08X} in the ROM collection"
            ));
            continue;
        };
        let rom = std::fs::read(path).unwrap();
        assert_eq!(mac_classic::media68k::rom_id(&rom), header);
        let m = floppy_boot(rom);
        assert!(m.hle_active(), "{header:08X}: the floppy hooks");
    }
}

/// System 7.0.1 from SCSI ID 0 in 4 MB, then at the Finder: keys (one of
/// them through the keypad prefix), the mouse, an 800K floppy in the
/// internal drive mounted beside the hard disk, and a save state that a
/// fresh machine runs on from.
#[test]
fn system_701_boots_from_scsi_and_takes_keys_the_mouse_and_a_floppy() {
    if !release_only() {
        return;
    }
    let (Ok(rom), Ok(hda), Ok(floppy)) = (
        mac_core::fixtures::read(repo(PLUS_V3)),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = plus(rom.clone(), 4096);
    m.attach_scsi_disk(0, hda);
    assert!(m.queue_floppy(1, floppy), "inserted once the Finder runs");
    let frame = run_to_finder(&mut m, 4000).expect("the Finder from SCSI");
    eprintln!("System 7.0.1 SCSI Finder at frame {frame}");
    assert!(m.bus.scsi.commands.len() > 500, "read over SCSI");
    assert_eq!(
        m.bus.read32(0x824) & 0xFF_FFFF,
        0x40_0000 - 0x5900,
        "ScrnBase"
    );

    // A (no prefix) and the left arrow (the keypad prefix, then the
    // Plus's code $46), each seen in the KeyMap while down.
    // The desktop's arrows are ADB's raw codes ($3B to $3E); the keypad's
    // 6 is its own key, not the top row's ($16); the keypad's + is the left
    // arrow's code under a Shift the keyboard adds.
    let keys: [(u8, &[u8]); 7] = [
        (0x00, &[0x00]),
        (0x7B, &[0x46]),
        (0x52, &[0x52]),
        (0x3B, &[0x46]),
        (0x3E, &[0x4D]),
        (0x58, &[0x58]),
        (0x45, &[0x38, 0x46]),
    ];
    for (key, codes) in keys {
        m.key_event(key, true);
        frames(&mut m, 10);
        assert_eq!(keymap(&mut m), codes, "key {key:02X} down");
        m.key_event(key, false);
        frames(&mut m, 10);
        assert!(keymap(&mut m).is_empty(), "key {key:02X} up");
    }

    // The mouse: 60 counts right, 40 down. A count that arrives while the
    // vertical blanking task updates the pointer is lost, as on the real
    // machine; the counts are spread out so that almost none are.
    let (v0, h0) = raw_mouse(&mut m);
    for _ in 0..20 {
        m.mouse_move(3, 2);
        m.step_frame();
    }
    frames(&mut m, 10);
    let (v1, h1) = raw_mouse(&mut m);
    assert!((58..=60).contains(&(h1 - h0)), "right {}", h1 - h0);
    assert!((38..=40).contains(&(v1 - v0)), "down {}", v1 - v0);

    // The floppy went in at the Finder and mounted beside the hard disk.
    frames(&mut m, 600);
    let vols = m.mounted_volumes();
    assert!(vols.len() >= 2, "the hard disk and the floppy: {vols:?}");
    assert!(m.sony_log.iter().any(|r| r.1 == 1), "the floppy was read");
    let _ = std::fs::write(
        repo("target/macplus_finder_701_scsi.png"),
        framebuffer_png(&m.framebuffer()),
    );

    // Save, restore into a fresh machine, and run on.
    let state = m.save_state();
    let mut back = plus(rom, 4096);
    back.load_state(&state).expect("the state loads");
    frames(&mut back, 120);
    assert!(back.fault().is_none() && back.finder_running());
    assert_eq!(back.mounted_volumes(), vols);
}
