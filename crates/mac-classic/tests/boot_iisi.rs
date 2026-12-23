//! Macintosh IIsi against its ROM (512 KB, checksum 36B7FB6C). Skipped when
//! the ROM or the disk is absent and in debug builds.
//!
//! The ROM picks the IIsi's entry of its machine table (VIA1 PA = $16 under
//! the mask $56), finds no FPU, sizes RAM, reads parameter RAM and the clock
//! from Egret and starts System 7.0.1 from SCSI to the Finder; Egret carries
//! the keyboard and the mouse (autopoll), a floppy mounts, a saved state
//! carries on, and Special > Shut Down ends in Egret's power-down command.
//! Also: 2 and 64 MB, the start-up chime, Special > Restart, a 1.44 MB
//! floppy, and System 7.5.3 from a copy of the sparse 2 GB disk. The 7.0.1
//! disk is read into memory: the file is never written.

use mac_classic::mac2::{Board, MacIIci};
use mac_core::Machine;

fn repo(rel: &str) -> std::path::PathBuf {
    mac_core::fixtures::locate(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

fn rom() -> Option<Vec<u8>> {
    mac_core::fixtures::read_any(&[
        repo("roms/68020-68030/MacIIsi_36B7FB6C.rom"),
        repo("roms/MacIIsi_36B7FB6C.rom"),
        repo("Macintosh/ROM/1990-10 - 36B7FB6C - Mac IIsi.ROM"),
    ])
    .filter(|r| r.len() == 0x8_0000)
}

fn run(m: &mut MacIIci, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// Low memory through the processor's map (the on-board video has the
/// bottom of RAM).
fn low(m: &mut MacIIci, a: usize, n: usize) -> u32 {
    let off = m.cpu.mmu.test(&mut m.bus, 0, 5, false).1.phys as usize;
    m.bus.ram[off + a..off + a + n]
        .iter()
        .fold(0, |v, &b| v << 8 | u32::from(b))
}

/// The pointer ($830 Mouse: v, h).
fn pointer(m: &mut MacIIci) -> (i16, i16) {
    (low(m, 0x830, 2) as i16, low(m, 0x832, 2) as i16)
}

/// Steer the pointer to (x, y) by small moves (the Mac OS accelerates fast ones).
fn point_at(m: &mut MacIIci, x: i16, y: i16) {
    for _ in 0..800 {
        let (v, h) = pointer(m);
        let (dx, dy) = (x - h, y - v);
        if dx == 0 && dy == 0 {
            break;
        }
        let step = |d: i16| d.signum() * if d.abs() > 24 { 4 } else { 1 };
        m.mouse_move(step(dx), step(dy));
        run(m, 2);
    }
    run(m, 10);
}

/// The machine at the Finder of System 7.0.1, or `None` (said) without the
/// ROM or the disk.
fn at_the_finder() -> Option<MacIIci> {
    with_ram(8)
}

/// An IIsi with `mb` megabytes at the Finder of System 7.0.1.
fn with_ram(mb: usize) -> Option<MacIIci> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let (Some(rom), Ok(hda)) = (
        rom(),
        mac_core::fixtures::read(repo("disks/System_7.0.1.hda")),
    ) else {
        return None;
    };
    let mut m = MacIIci::new_board(Board::Iisi, rom, mb << 20);
    m.set_clock_unix(1_000_000_000);
    m.bus.scsi.attach_disk(0, hda);
    to_the_finder(&mut m, 6000);
    Some(m)
}

fn to_the_finder(m: &mut MacIIci, max: u32) {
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

#[test]
fn system_7_0_1_starts_on_the_iisi_with_keyboard_mouse_and_clock_through_egret() {
    let Some(mut m) = at_the_finder() else {
        return;
    };
    assert_eq!(m.board(), Board::Iisi);
    assert_eq!(low(&mut m, 0xCB3, 1), 12, "BoxFlag: the IIsi");
    assert!(!m.bus.overlay());
    assert!(m.bus.scsi.blocks_read > 500);
    assert!(m.bus.egret.autopoll, "the ROM asked Egret to poll the bus");
    // The clock: set from Egret at start-up, a second every 60 frames since.
    let t0 = low(&mut m, 0x20C, 4);
    assert!(t0 >= 1_000_000_000 + 2_082_844_800, "Time {t0}");
    run(&mut m, 120);
    let t1 = low(&mut m, 0x20C, 4);
    assert!((1..=3).contains(&t1.wrapping_sub(t0)), "Time {t0} -> {t1}");
    // The mouse: Egret's packets of register 0 move the pointer.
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
    assert_eq!(low(&mut m, 0x174, 4) >> 24, 0x01, "A is down");
    m.key_event(0x00, false);
    run(&mut m, 10);
    assert_eq!(low(&mut m, 0x174, 4), 0, "A is up");
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// Names of the mounted volumes (the VCB queue, through the OS 24-bit map).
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

/// A floppy put in at the Finder mounts (the `.Sony` hooks are the IIci's,
/// at the same addresses in this ROM), and a state saved there loads into
/// another IIsi and runs on with Egret still polling.
#[test]
fn a_floppy_mounts_on_the_iisi_and_a_saved_state_carries_on() {
    let Some(mut m) = at_the_finder() else {
        return;
    };
    let Ok(fd) = mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")) else {
        return;
    };
    assert!(m.hle_active(), "the .Sony hooks of 36B7FB6C");
    assert!(m.insert_floppy_now(1, fd));
    run(&mut m, 200);
    assert!(
        volumes(&m).iter().any(|v| v == "System Tools"),
        "{:?}",
        volumes(&m)
    );
    assert!(m.fd_io[0][0] > 10, "sectors read: {:?}", m.fd_io);
    let state = m.save_state();
    let rom = m.bus.rom.clone();
    let mut back = MacIIci::new_board(Board::Iisi, rom, 8 << 20);
    back.load_state(&state).expect("the state loads");
    assert_eq!((back.board(), back.cpu.pc), (Board::Iisi, m.cpu.pc));
    let before = pointer(&mut back);
    for _ in 0..30 {
        back.mouse_move(4, 3);
        back.step_frame();
    }
    run(&mut back, 30);
    let after = pointer(&mut back);
    assert!(after.1 > before.1 + 60, "{before:?} -> {after:?}");
    assert!(!back.cpu.halted && back.fault().is_none());
}

/// Special > Shut Down: the Finder quits and the Mac OS asks Egret to cut
/// the power; nothing runs afterwards (no "you may now switch off" dialog
/// to wait at). A reset switches the machine on again.
#[test]
fn shut_down_on_the_iisi_powers_off_through_egret() {
    let Some(mut m) = at_the_finder() else {
        return;
    };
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
    assert_eq!(m.restarts, 0);
    Machine::reset(&mut m);
    assert!(!m.powered_off);
    run(&mut m, 30);
    assert_ne!(m.cpu.pc, pc, "switched on again");
}

/// The top of RAM the Mac OS keeps (low memory `$1EF8`).
const TOP_OF_RAM: usize = 0x1EF8;

/// 2 MB (the least System 7 starts in) and 64 MB (the desktop's limit)
/// both reach the Finder, and the Mac OS sees all of it.
#[test]
fn the_smallest_and_largest_memory_of_the_iisi_start() {
    for mb in [2usize, 64] {
        let Some(mut m) = with_ram(mb) else {
            return;
        };
        let top = low(&mut m, TOP_OF_RAM, 4);
        assert_eq!(top as usize, mb << 20, "{mb} MB: the top of RAM");
    }
}

/// The start-up chime: the ROM plays its chord on the ASC within the first
/// second and lets it fade.
#[test]
fn the_iisi_plays_its_start_up_chime() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = MacIIci::new_board(Board::Iisi, rom, 8 << 20);
    let mut peaks = Vec::new();
    let mut audio = Vec::new();
    for _ in 0..120 {
        m.step_frame();
        audio.clear();
        m.drain_audio(&mut audio);
        peaks.push(audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0));
    }
    let loud: Vec<usize> = (0..peaks.len()).filter(|&f| peaks[f] > 2000).collect();
    assert!(loud.len() >= 10, "frames with sound: {loud:?}");
    let (first, last) = (loud[0], loud[loud.len() - 1]);
    assert!(peaks[first + 2] > peaks[last] * 2, "it fades: {peaks:?}");
}

/// Special > Restart: System 7.0.1 restarts the IIsi with the processor's
/// RESET instruction and a jump into the ROM (not Egret's reset command),
/// and the machine comes back to the Finder.
#[test]
fn restart_from_the_finder_on_the_iisi_comes_back_to_the_finder() {
    let Some(mut m) = at_the_finder() else {
        return;
    };
    let resets = m.bus.resets;
    // Special (the fifth menu) > Restart (the item above Shut Down).
    point_at(&mut m, 230, 9);
    m.mouse_button(true);
    run(&mut m, 10);
    point_at(&mut m, 240, 125);
    m.mouse_button(false);
    let mut frames = 0;
    while m.bus.resets == resets && frames < 1800 {
        m.step_frame();
        frames += 1;
    }
    assert!(m.bus.resets > resets, "restarted; pc {:08X}", m.cpu.pc);
    assert!(!m.powered_off);
    // The ROM tests RAM and starts the Mac OS from the disk again.
    let blocks = m.bus.scsi.blocks_read;
    run(&mut m, 900);
    to_the_finder(&mut m, 6000);
    assert!(
        m.bus.scsi.blocks_read > blocks + 500,
        "the system read again: {blocks} -> {}",
        m.bus.scsi.blocks_read
    );
}

/// A 1.44 MB disk mounts (the IIsi has the SuperDrive).
#[test]
fn a_1_44_mb_floppy_mounts_on_the_iisi() {
    let Some(mut m) = at_the_finder() else {
        return;
    };
    let Ok(fd) = mac_core::fixtures::read(repo("disks/System_6.0.8.dsk")) else {
        return;
    };
    assert_eq!(fd.len(), 1_474_560);
    assert!(m.insert_floppy_now(1, fd));
    run(&mut m, 300);
    assert!(
        volumes(&m).iter().any(|v| v == "System Startup"),
        "{:?}; sectors {:?}",
        volumes(&m),
        m.fd_io
    );
}

/// System 7.5.3 (on a copy of the sparse 2 GB disk) starts to the Finder.
#[test]
fn system_7_5_3_starts_on_the_iisi() {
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
        mac_core::fixtures::skip("Quadra_2047MB_ID1.hda is not a sparse image");
        return;
    }
    let dir = mac_core::fixtures::ScratchDir::new("iisi-753");
    std::fs::write(dir.join("disk.hda"), disk).expect("copy the disk");
    let mut m = MacIIci::new_board(Board::Iisi, rom, 8 << 20);
    m.set_clock_unix(1_000_000_000);
    let img = mac_core::sparse::SparseImage::open(&dir.join("disk.hda")).expect("sparse image");
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    to_the_finder(&mut m, 8000);
    assert_eq!(low(&mut m, 0xCB3, 1), 12, "BoxFlag: the IIsi");
}
