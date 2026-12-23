//! Macintosh Quadra 900 against the shared Quadra 700/900 ROM (1 MB, checksum
//! 420DBFF3). Skipped when the ROM or a disk is absent and in debug builds.
//!
//! The ROM's hardware decoder picks the Quadra 900 entry (VIA1 PA = $D1),
//! loads and verifies the 6502 firmware of the SCC IOP, talks to Egret (PRAM,
//! clock) and plays the start-up chime; the SWIM IOP's firmware model then
//! carries ADB (keyboard and mouse by autopoll) and the floppy drives, and
//! System 7.0.1 and System 7.5.3 start from SCSI to the Finder. The disks are
//! copies in the temporary directory, deleted at the end.

use mac_classic::quadra700::Quadra700;
use mac_classic::Guest68k;
use mac_core::Machine;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rom() -> Option<Vec<u8>> {
    mac_core::fixtures::read_any(&[
        root().join("roms/68040/Quadra700-900_420DBFF3.rom"),
        root().join("roms/Quadra700_420DBFF3.rom"),
    ])
    .filter(|r| r.len() == 0x10_0000)
}

fn release_only() -> bool {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return false;
    }
    true
}

/// A private copy of `disks/<name>` in its own temporary folder.
struct Copy(std::path::PathBuf);

impl Copy {
    fn of(name: &str, tag: &str) -> Option<Copy> {
        let bytes = mac_core::fixtures::read(root().join("disks").join(name)).ok()?;
        let dir = std::env::temp_dir().join(format!("q900-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join("disk.img");
        std::fs::write(&path, bytes).ok()?;
        Some(Copy(path))
    }

    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.0).expect("the copy")
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn run(m: &mut Quadra700, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

fn app_name(m: &mut Quadra700) -> String {
    use mac_cpu_68k::Bus;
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

fn lm16(m: &mut Quadra700, a: u32) -> i16 {
    use mac_cpu_68k::Bus;
    m.bus.read16(a) as i16
}

fn lm32(m: &mut Quadra700, a: u32) -> u32 {
    use mac_cpu_68k::Bus;
    m.bus.read32(a)
}

/// The pointer ($830 Mouse: v, h).
fn pointer(m: &mut Quadra700) -> (i16, i16) {
    (lm16(m, 0x830), lm16(m, 0x832))
}

/// Steer the pointer to (x, y) by small moves (the Mac OS accelerates fast ones).
fn point_at(m: &mut Quadra700, x: i16, y: i16) {
    for _ in 0..800 {
        let (v, h) = pointer(m);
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

fn names(m: &mut Quadra700) -> Vec<String> {
    m.mounted_volumes().into_iter().map(|v| v.0).collect()
}

#[test]
fn the_rom_picks_the_quadra_900_entry_and_loads_the_scc_iop_firmware() {
    if !release_only() {
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = Quadra700::new_quadra900(rom.clone(), 8 << 20);
    assert!(m.is_quadra900());
    // The decoder loop of the ROM ($2F7C-$2F96) matches its table entry for
    // kind $0E (the one with four 64 MB RAM banks) and loads its hardware
    // configuration flags ($07A31807).
    let mut flags = None;
    for _ in 0..2000 {
        if m.cpu.pc == 0x2F44 {
            flags = Some((m.cpu.d[0], m.cpu.a[1]));
            break;
        }
        m.step();
    }
    let (d0, a1) = flags.expect("the decoder ran");
    assert_eq!(d0 >> 8, 0x07A318, "hardware flags of the Quadra 900 entry");
    assert_eq!(a1, 0x388C, "table entry of kind $0E");
    // The Quadra 700 takes a different entry from the same ROM.
    let mut q = Quadra700::new(rom, 8 << 20);
    let mut a1_700 = None;
    for _ in 0..2000 {
        if q.cpu.pc == 0x2F44 {
            a1_700 = Some(q.cpu.a[1]);
            break;
        }
        q.step();
    }
    assert_eq!(a1_700, Some(0x390C), "kind $10 entry");
    // Further on the ROM downloads the IOP's 18-byte test program ($7FEE-$7FFF)
    // and starts the IOP (control $36).
    for _ in 0..30 {
        for _ in 0..60_000 {
            m.step();
        }
        if m.bus.iop_scc.running() {
            break;
        }
    }
    assert!(
        m.bus.iop_scc.running(),
        "control {:02X}",
        m.bus.iop_scc.control()
    );
    let code = [
        0xA9u8, 0x81, 0x8D, 0x30, 0xF0, 0xA9, 0x44, 0x8D, 0x31, 0xF0, 0x80, 0xFE,
    ];
    for (i, b) in code.iter().enumerate() {
        assert_eq!(m.bus.iop_scc.ram_byte(0x7FEE + i as u16), *b, "byte {i}");
    }
    assert_eq!(m.bus.iop_scc.ram_byte(0x7FFA), 0xEE, "reset vector low");
    assert_eq!(m.bus.iop_scc.ram_byte(0x7FFB), 0x7F, "reset vector high");
}

#[test]
fn the_rom_talks_to_egret_initialises_pram_starts_both_iops_and_chimes() {
    if !release_only() {
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = Quadra700::new_quadra900(rom, 8 << 20);
    let mut audio = Vec::new();
    for _ in 0..200 {
        m.step_frame();
        m.drain_audio(&mut audio);
    }
    // The conversations of the polled driver: type 1 (pseudo), command 7 (read
    // PRAM) with an address word; the answer is type, flags, command, data.
    let reads: Vec<_> = m
        .bus
        .egret
        .packets
        .iter()
        .filter(|p| p.0[..2] == [1, 0x07])
        .collect();
    assert!(!reads.is_empty(), "Egret was addressed");
    for (q, a) in &reads {
        assert_eq!(q.len(), 4);
        assert_eq!(&a[..3], &[1, 0, 0x07]);
    }
    // The ROM zaps the invalid PRAM: writes (command $0C) and reads back.
    assert!(m.bus.egret.packets.iter().any(|p| p.0[..2] == [1, 0x0C]));
    assert_eq!(m.bus.rtc.pram[0xF9], 1, "PRAM byte $F9 written by the ROM");
    // The chime played through the ASC.
    // (The chime data is hardware-compressed, so the samples are silent.)
    assert!(
        !audio.is_empty() && m.bus.asc.fifo_writes > 10_000,
        "the start-up chime"
    );
    // Both IOPs run their firmware; the ADB Manager found the keyboard and
    // the mouse through the SWIM IOP and set its autopoll list.
    for _ in 0..400 {
        if m.bus.iop_swim.running() && m.bus.swim_fw.autopoll_map != 0 {
            break;
        }
        m.step_frame();
    }
    assert!(m.bus.iop_scc.running() && m.bus.iop_swim.running());
    assert_eq!(m.bus.swim_fw.autopoll_map, 0x000C, "addresses 2 and 3");
    assert!(m.bus.swim_fw.autopoll);
    // The ROM asked for Egret's one-second packets carrying the time.
    assert_eq!(m.bus.egret.one_second_mode, 3);
    // With no disk the ROM waits for one: nothing faulted on the way.
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// System 7.0.1 from SCSI to the Finder: the keyboard and the mouse reach it
/// through the SWIM IOP, the clock runs on Egret's one-second packets, and
/// a floppy put in at the Finder mounts and is read through the IOP.
#[test]
fn system_7_0_1_boots_from_scsi_with_keyboard_mouse_clock_and_floppy() {
    if !release_only() {
        return;
    }
    let (Some(rom), Some(hd), Some(fd)) = (
        rom(),
        Copy::of("System_7.0.1.hda", "701"),
        Copy::of("System_7.0.1_Disk_Tools.img", "701-fd"),
    ) else {
        return;
    };
    let mut m = Quadra700::new_quadra900(rom, 8 << 20);
    m.set_clock_unix(1_000_000_000);
    m.attach_scsi_disk(0, hd.bytes());
    let at = to_finder(&mut m, "System 7.0.1");
    assert!(at < 1200, "Finder at frame {at}");
    assert!(m.bus.scsi.blocks_read > 500);
    // The clock: set from Egret at start-up, a second every 60 frames since.
    let t0 = lm32(&mut m, 0x20C);
    assert!(t0 >= 1_000_000_000 + 2_082_844_800, "Time {t0}");
    run(&mut m, 120);
    let t1 = lm32(&mut m, 0x20C);
    assert!((1..=3).contains(&t1.wrapping_sub(t0)), "Time {t0} -> {t1}");
    // The mouse: autopolled ADB register 0 moves the pointer.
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
    // The keyboard: KeyMap ($174) follows a key held and let go ('A', code 0).
    m.key_event(0x00, true);
    run(&mut m, 10);
    assert_eq!(lm32(&mut m, 0x174) >> 24, 0x01, "A is down");
    m.key_event(0x00, false);
    run(&mut m, 10);
    assert_eq!(lm32(&mut m, 0x174), 0, "A is up");
    // A floppy at the Finder: the IOP says so, the volume mounts and the
    // Finder reads it.
    assert!(m.insert_floppy_now(1, fd.bytes()));
    let mut frames = 0;
    while !names(&mut m).iter().any(|n| n == "Disk Tools") && frames < 900 {
        m.step_frame();
        frames += 1;
    }
    assert!(
        names(&mut m).iter().any(|n| n == "Disk Tools"),
        "{:?}",
        names(&mut m)
    );
    // Mounting reads five blocks; the Finder reads more (its desktop
    // database) once the clock has moved on.
    run(&mut m, 300);
    assert!(
        m.fd_io[0][0] > 10,
        "the Finder read the disk: {:?}",
        m.fd_io
    );
    assert!(m.bus.floppy.is_some(), "the disk stays in");
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// System 7.5.3 (SCSI Manager 4.3 drives both of the machine's 53C96 chips)
/// to the Finder; a state saved and loaded there runs on and restarts
/// (Special > Restart); Special > Shut Down on the first one ends in
/// Egret's power-down command.
#[test]
fn system_7_5_3_boots_saves_its_state_restarts_and_shuts_down_through_egret() {
    if !release_only() {
        return;
    }
    let (Some(rom), Some(disk)) = (rom(), Copy::of("Quadra_2047MB_ID1.hda", "753")) else {
        return;
    };
    if !disk.bytes().starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    }
    let mut m = Quadra700::new_quadra900(rom.clone(), 32 << 20);
    let img = mac_core::sparse::SparseImage::open(&disk.0).expect("sparse image");
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    let at = to_finder(&mut m, "System 7.5.3");
    assert!(at < 2400, "Finder at frame {at}");
    assert!(
        m.bus.esp_ext.commands > 0,
        "SCSI Manager 4.3 looked at the second bus"
    );
    // Save and load: the machine carries on from the same place.
    let state = m.save_state();
    let mut back = Quadra700::new_quadra900(rom, 32 << 20);
    back.load_state(&state).expect("the state loads");
    assert!(back.is_quadra900());
    assert_eq!(back.cpu.pc, m.cpu.pc);
    assert_eq!(back.bus.swim_fw.autopoll_map, 0x000C);
    assert_eq!(back.bus.egret.one_second_mode, 3);
    assert!(back.bus.iop_swim.running());
    run(&mut back, 120);
    assert_eq!(app_name(&mut back), "Finder");
    assert!(!back.cpu.halted && back.fault().is_none());
    // Special > Restart (the item above Shut Down) on the loaded machine:
    // the Mac OS starts the ROM over (its RESET instruction) with Egret in
    // the middle of its one-second packets, and comes back to the Finder.
    let resets = back.bus.resets;
    point_at(&mut back, 230, 9);
    back.mouse_button(true);
    run(&mut back, 10);
    point_at(&mut back, 240, 125);
    back.mouse_button(false);
    let mut frames = 0;
    while back.bus.resets == resets && frames < 1800 {
        back.step_frame();
        frames += 1;
    }
    assert!(back.bus.resets > resets, "the restart");
    run(&mut back, 300);
    to_finder(&mut back, "after the restart");
    assert_eq!(back.bus.egret.one_second_mode, 3, "the clock packets again");
    assert!(!back.powered_off);
    // Special (the fifth menu) > Shut Down (its last item).
    point_at(&mut m, 230, 9);
    m.mouse_button(true);
    run(&mut m, 10);
    point_at(&mut m, 240, 141);
    m.mouse_button(false);
    let mut frames = 0;
    while !m.powered_off && frames < 1800 {
        m.step_frame();
        frames += 1;
    }
    assert!(
        m.powered_off,
        "Egret's power-down; last packets {:02X?}",
        &m.bus.egret.packets[m.bus.egret.packets.len().saturating_sub(4)..]
    );
    let pc = m.cpu.pc;
    run(&mut m, 30);
    assert_eq!(m.cpu.pc, pc, "nothing runs once off");
}

/// Mac OS 8.1 starts on the Quadra 900 with 64 MB from its HFS volume,
/// wrapped with Apple's SCSI driver, and reaches the Finder as 8.1.
#[test]
fn mac_os_8_1_reaches_the_finder_on_the_quadra_900() {
    if !release_only() {
        return;
    }
    let (Some(rom), Ok(hfv), Ok(driver)) = (
        rom(),
        mac_core::fixtures::read(root().join("disks/Macintosh/Volumes/Mac OS 8.1.hfv")),
        mac_core::fixtures::read(root().join("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    let disk = mac_core::hda::ensure_partitioned(&hfv, Some(&driver)).expect("wrapped");
    let mut m = Quadra700::new_quadra900(rom, 64 << 20);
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
