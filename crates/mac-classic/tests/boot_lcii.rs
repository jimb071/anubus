//! Macintosh LC II against its ROM (512 KB, checksum 35C28F5F). Skipped
//! when the ROM or a disk is absent and in debug builds.
//!
//! The LC II's ROM has one record for the V8, the LC's (box flag 13): it
//! tells the V8 from the IIsi's glue as on the Classic II, sizes the 4 MB
//! on the board and the SIMMs through the pseudo-VIA's configuration
//! register, finds 512 KB of video RAM at `$F4_0000`, reads the monitor's
//! sense lines and starts System 7.0.1 from SCSI to the Finder at 640x480
//! (System 7.5.3 then says it is an LC II: box flag 31, Gestalt 37, and
//! runs in colour). The 12-inch monitor gives 512x384; every memory size
//! is there for the Mac OS, up to the V8's 10 MB; the chime plays through
//! the V8's sound; a floppy mounts and a state saved to a file carries on.
//! System 7.0.1's disk is read into memory; the System 7.5.3 test works on
//! its own copy of the sparse disk in a scratch folder.

use mac_classic::mac2::{v8_monitor, Board, MacIIci, LC_II_RAM_MB};
use mac_core::colorfb::Depth;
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
        repo("roms/68020-68030/MacLCII_35C28F5F.rom"),
        repo("roms/MacLCII_35C28F5F.rom"),
    ])
    // Check the checksum: the collection's file names are not reliable.
    .filter(|r| r.len() == 0x8_0000 && r[..4] == [0x35, 0xC2, 0x8F, 0x5F])
}

fn run(m: &mut MacIIci, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// Low memory through the processor's map.
fn low(m: &mut MacIIci, a: u32, n: usize) -> u32 {
    (0..n as u32).fold(0, |v, k| {
        let pa = m.cpu.mmu.test(&mut m.bus, a + k, 5, false).1.phys;
        let pa = if m.cpu.mmu.active { pa } else { a + k };
        v << 8 | u32::from(m.bus.peek8(pa).unwrap_or(0))
    })
}

/// The pointer ($830 Mouse: v, h).
fn pointer(m: &mut MacIIci) -> (i16, i16) {
    (low(m, 0x830, 2) as i16, low(m, 0x832, 2) as i16)
}

/// The screen as 0x00RRGGBB pixels, with its size.
fn screen(m: &MacIIci) -> (u32, u32, Depth, Vec<u32>) {
    let f = m.color_frame().expect("the V8's picture");
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    (f.width, f.height, f.depth, px)
}

/// A dark pixel (the Mac OS's black is not always 0: `$050505` seen).
fn dark(p: u32) -> bool {
    [p >> 16, p >> 8, p].iter().all(|c| c & 0xFF < 0x40)
}

/// An LC II with `mb` megabytes and the monitor `monitor` at the Finder of
/// System 7.0.1, or `None` (said) without the ROM or the disk.
fn at_the_finder(mb: usize, monitor: u8) -> Option<MacIIci> {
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
    let mut m = MacIIci::new_board(Board::LcII, rom, mb << 20);
    m.set_v8_monitor(monitor);
    m.set_clock_unix(1_000_000_000);
    m.bus.scsi.attach_disk(0, hda);
    let mut frames = 0;
    while !m.finder_running() && frames < 6000 {
        m.step_frame();
        frames += 1;
    }
    assert!(
        m.finder_running(),
        "no Finder after {frames} frames; pc={:08X}",
        m.cpu.pc
    );
    run(&mut m, 300);
    assert!(!m.cpu.halted && m.fault().is_none());
    Some(m)
}

#[test]
fn system_7_0_1_starts_on_the_lc_ii_at_640x480() {
    let Some(mut m) = at_the_finder(4, v8_monitor::RGB_13) else {
        return;
    };
    assert_eq!(m.board(), Board::LcII);
    assert_eq!(low(&mut m, 0xCB3, 1), 13, "BoxFlag: the LC's record");
    assert_eq!(
        low(&mut m, 0x824, 4),
        0x50F4_0000,
        "ScrnBase: the V8's video RAM"
    );
    assert!(m.bus.scsi.blocks_read > 500);
    assert!(m.bus.egret.autopoll, "the ROM asked Egret to poll the bus");
    // 640x480; the menu bar white, the desktop's grey half black.
    assert_eq!(m.screen_size(), (640, 480));
    let (w, h, depth, px) = screen(&m);
    assert_eq!((w, h, depth), (640, 480, Depth::Bpp1));
    let black = |row: u32| (0..w).filter(|&x| dark(px[(row * w + x) as usize])).count();
    assert!(black(5) < 200, "menu bar row: {}", black(5));
    assert!(
        (200..440).contains(&black(400)),
        "desktop row: {}",
        black(400)
    );
    // The keyboard: KeyMap ($174) follows a key held and let go ('A', code 0).
    m.key_event(0x00, true);
    run(&mut m, 10);
    assert_eq!(low(&mut m, 0x174, 4) >> 24, 0x01, "A is down");
    m.key_event(0x00, false);
    run(&mut m, 10);
    assert_eq!(low(&mut m, 0x174, 4), 0, "A is up");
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
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// The 12-inch monitor's sense code: the ROM opens the 512x384 sResource
/// and the Finder's screen is that size.
#[test]
fn the_12_inch_monitor_gives_512x384() {
    let Some(m) = at_the_finder(4, v8_monitor::RGB_12) else {
        return;
    };
    assert_eq!(m.screen_size(), (512, 384));
    let (w, h, _, px) = screen(&m);
    assert_eq!((w, h), (512, 384));
    // The menu bar is drawn across the narrower screen: the line under it
    // is dark from edge to edge (510 of 512 pixels seen).
    let row = |y: u32| (0..w).filter(|&x| dark(px[(y * w + x) as usize])).count();
    let rows: Vec<usize> = (0..30).map(row).collect();
    assert!(
        rows.iter().any(|&n| n as u32 >= w - 4),
        "no menu bar line: {rows:?}"
    );
}

/// Each memory size is all there for the Mac OS, up to the V8's 10 MB:
/// its top buffers (`BufPtr`, `$10C`) are just under the top of RAM. With
/// 12 MB installed (8 MB of SIMMs) only 2 MB of the board's 4 MB shows.
#[test]
fn every_memory_size_of_the_lc_ii_starts() {
    for mb in LC_II_RAM_MB {
        let Some(mut m) = at_the_finder(mb as usize, v8_monitor::RGB_13) else {
            return;
        };
        let top = low(&mut m, 0x10C, 4);
        let want = mb.min(10) << 20;
        assert!(
            top <= want && top > want - 0x10_0000,
            "{mb} MB: BufPtr {top:08X}"
        );
    }
}

/// Names of the mounted volumes (the VCB queue).
fn volumes(m: &mut MacIIci) -> Vec<String> {
    let mut out = Vec::new();
    let mut v = low(m, 0x358, 4) & 0xFF_FFFF;
    for _ in 0..16 {
        if v == 0 || v >= 0xA0_0000 {
            break;
        }
        let n = low(m, v + 44, 1);
        out.push(
            (0..n.min(27))
                .map(|i| char::from(low(m, v + 45 + i, 1) as u8))
                .collect(),
        );
        v = low(m, v, 4) & 0xFF_FFFF;
    }
    out
}

/// A floppy put in at the Finder mounts (the `.Sony` hooks are the
/// Classic II's, at the same addresses in this ROM), and a state saved to a
/// file there loads into another LC II, with its video RAM, and runs on.
#[test]
fn a_floppy_mounts_on_the_lc_ii_and_a_saved_state_carries_on() {
    let dir = mac_core::fixtures::ScratchDir::new("lcii-state");
    let Some(mut m) = at_the_finder(4, v8_monitor::RGB_13) else {
        return;
    };
    let Ok(fd) = mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")) else {
        return;
    };
    assert!(m.hle_active(), "the .Sony hooks of 35C28F5F");
    assert!(m.insert_floppy_now(1, fd));
    run(&mut m, 200);
    let names = volumes(&mut m);
    assert!(names.iter().any(|v| v == "System Tools"), "{names:?}");
    let path = dir.join("lcii.state");
    std::fs::write(&path, m.save_state()).expect("write the state");
    let rom = m.bus.rom.clone();
    let mut back = MacIIci::new_board(Board::LcII, rom, 4 << 20);
    back.load_state(&std::fs::read(&path).expect("read the state"))
        .expect("the state loads");
    assert_eq!((back.board(), back.cpu.pc), (Board::LcII, m.cpu.pc));
    assert_eq!(screen(&back).3, screen(&m).3, "the same picture");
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

/// The start-up chime through the V8's sound, as on the Classic II: FIFO A
/// is fed, the chord is heard, and it ends in silence.
#[test]
fn the_lc_ii_chimes_through_the_v8_and_falls_silent() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = MacIIci::new_board(Board::LcII, rom, 4 << 20);
    assert_eq!(m.bus.asc.read(0x800), mac_devices::asc::V8_VERSION);
    let listen = |m: &mut MacIIci, frames: u32| {
        let w = m.bus.asc.fifo_writes;
        let mut pcm = Vec::new();
        m.drain_audio(&mut pcm);
        let mut peak = 0;
        for _ in 0..frames {
            m.step_frame();
            pcm.clear();
            m.drain_audio(&mut pcm);
            peak = pcm.iter().map(|s| s.unsigned_abs()).fold(peak, u16::max);
        }
        (m.bus.asc.fifo_writes - w, peak)
    };
    let (writes, peak) = listen(&mut m, 180);
    assert!(writes > 20_000, "the chime streamed ({writes} bytes)");
    assert!(peak > 4000, "the chime was heard (peak {peak})");
    let (writes, peak) = listen(&mut m, 60);
    assert_eq!(writes, 0, "the chime ended");
    assert!(peak < 64, "silence after the chime (peak {peak})");
}

/// System 7.5.3, from a copy of the sparse disk: it knows the machine as an
/// LC II (box flag 31) and the Finder's screen is in colour.
#[test]
fn system_7_5_3_starts_on_the_lc_ii_in_colour() {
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
    let dir = mac_core::fixtures::ScratchDir::new("lcii-753");
    std::fs::write(dir.join("disk.hda"), disk).expect("copy the disk");
    let mut m = MacIIci::new_board(Board::LcII, rom, 8 << 20);
    m.set_clock_unix(1_000_000_000);
    let img = mac_core::sparse::SparseImage::open(&dir.join("disk.hda")).expect("sparse image");
    m.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    let mut frames = 0;
    while !m.finder_running() && frames < 8000 {
        m.step_frame();
        frames += 1;
    }
    assert!(
        m.finder_running(),
        "no Finder after {frames} frames; pc={:08X}",
        m.cpu.pc
    );
    run(&mut m, 600);
    assert!(!m.cpu.halted && m.fault().is_none());
    assert_eq!(low(&mut m, 0xCB3, 1), 31, "BoxFlag: the LC II");
    let (w, h, depth, px) = screen(&m);
    assert_eq!((w, h), (640, 480));
    assert_ne!(depth, Depth::Bpp1, "a colour depth");
    let mut colours: Vec<u32> = px.iter().map(|p| p & 0xFF_FFFF).collect();
    colours.sort_unstable();
    colours.dedup();
    assert!(colours.len() > 4, "{} colours on the screen", colours.len());
}
