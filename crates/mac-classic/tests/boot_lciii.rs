//! Macintosh LC III against its ROM (1 MB, checksum ECBBC41C). Skipped
//! when the ROM or the disk is absent and in debug builds.
//!
//! The ROM tells the Sonora from the other decoders by VIA1 not repeating
//! at `$5010_1C00` and below, picks the LC III's entry (box flag 21), sizes
//! the linear RAM, reads the monitor's sense code and sets the video mode,
//! and starts System 7.5.3 from SCSI to the Finder in colour (System 7.0.1
//! says it does not work on this model, as on the real machine). The
//! start-up chime plays; a state saved to a file carries on; the 16-inch
//! monitor's sense code gives 832x624; Shut Down ends at the switch-off
//! message (the machine has no soft power) and its Restart button starts
//! it again. Each test works on its own copy of the sparse System 7.5.3
//! disk in a scratch folder.

use mac_classic::mac2::{sonora_monitor, Board, MacIIci, LC_III_RAM_MB};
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
        repo("roms/68020-68030/MacLCIII_ECBBC41C.rom"),
        repo("roms/MacLCIII_ECBBC41C.rom"),
    ])
    // A file of this name in some collections holds another machine's ROM.
    .filter(|r| r.len() == 0x10_0000 && r[..4] == [0xEC, 0xBB, 0xC4, 0x1C])
}

/// Where the ROM leaves the top of physical RAM in low memory (`MemTop`,
/// `$108`, holds it during the start and something else at the Finder).
const TOP_OF_RAM: u32 = 0x1EF8;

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

/// The ROM and a scratch copy of the System 7.5.3 disk, or `None` (said).
fn fixtures(tag: &str) -> Option<(Vec<u8>, mac_core::fixtures::ScratchDir)> {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return None;
    }
    let rom = rom()?;
    let disk = mac_core::fixtures::read(repo("disks/Quadra_2047MB_ID1.hda")).ok()?;
    if !disk.starts_with(b"MCSPARSE") {
        mac_core::fixtures::skip("Quadra_2047MB_ID1.hda is not a sparse image");
        return None;
    }
    let dir = mac_core::fixtures::ScratchDir::new(tag);
    std::fs::write(dir.join("disk.hda"), disk).expect("copy the disk");
    Some((rom, dir))
}

/// An LC III with `mb` megabytes and the monitor `monitor` at the Finder
/// of System 7.5.3 (the disk in `dir`).
fn at_the_finder(
    rom: Vec<u8>,
    dir: &mac_core::fixtures::ScratchDir,
    mb: usize,
    monitor: u8,
) -> MacIIci {
    let mut m = MacIIci::new_board(Board::LcIII, rom, mb << 20);
    m.set_sonora_monitor(monitor);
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
    run(&mut m, 300);
    assert!(!m.cpu.halted && m.fault().is_none());
    m
}

#[test]
fn system_7_5_3_starts_on_the_lc_iii_in_colour() {
    let Some((rom, dir)) = fixtures("lciii-start") else {
        return;
    };
    let mut m = at_the_finder(rom, &dir, 8, sonora_monitor::RGB_13);
    assert_eq!(m.board(), Board::LcIII);
    assert_eq!(low(&mut m, 0xCB3, 1), 21, "BoxFlag: the LC III");
    assert!(!m.bus.overlay());
    assert!(m.bus.scsi.blocks_read > 2000);
    assert!(m.bus.egret.autopoll, "the ROM asked Egret to poll the bus");
    assert_eq!(low(&mut m, TOP_OF_RAM, 4), 8 << 20, "the top of RAM");
    // The 13-inch monitor: 640x480 from the Sonora's own video RAM, with
    // more than black and white on it (the desktop's grey, the menu bar's
    // white, the Apple menu's colours).
    assert_eq!(m.screen_size(), (640, 480));
    let f = m.color_frame().expect("the Sonora's frame");
    assert_eq!((f.width, f.height), (640, 480));
    let mut seen = std::collections::HashSet::new();
    for row in [5usize, 300] {
        for x in 0..f.stride {
            seen.insert(f.vram[row * f.stride + x]);
        }
    }
    assert!(seen.len() > 2, "pixel bytes seen: {seen:?}");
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
    // A state saved to a file loads into another LC III and runs on.
    let path = dir.join("lciii.state");
    std::fs::write(&path, m.save_state()).expect("write the state");
    let mut back = MacIIci::new_board(Board::LcIII, m.bus.rom.clone(), 8 << 20);
    let img = mac_core::sparse::SparseImage::open(&dir.join("disk.hda")).expect("sparse image");
    back.load_state(&std::fs::read(&path).expect("read the state"))
        .expect("the state loads");
    back.bus
        .scsi
        .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
    assert_eq!((back.board(), back.cpu.pc), (Board::LcIII, m.cpu.pc));
    assert_eq!(back.screen_size(), (640, 480));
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

/// The 16-inch monitor's sense code: the ROM picks the 832x624 mode and
/// the Mac OS starts on it.
#[test]
fn the_lc_iii_starts_at_832x624_on_a_16_inch_monitor() {
    let Some((rom, dir)) = fixtures("lciii-16in") else {
        return;
    };
    let mut m = at_the_finder(rom, &dir, 8, sonora_monitor::RGB_16);
    assert_eq!(m.screen_size(), (832, 624));
    let f = m.color_frame().expect("the Sonora's frame");
    assert_eq!((f.width, f.height), (832, 624));
    // The main screen's GDevice (MainDevice, `$8A4`, a handle) covers the
    // whole picture (gdRect at +34: top, left, bottom, right).
    let handle = low(&mut m, 0x8A4, 4);
    let dev = low(&mut m, handle, 4);
    let rect = (low(&mut m, dev + 34 + 4, 2), low(&mut m, dev + 34 + 6, 2));
    assert_eq!(rect, (624, 832), "MainDevice gdRect bottom, right");
}

/// The smallest and largest memory the machine takes are all there for the
/// Mac OS ([`TOP_OF_RAM`]).
#[test]
fn the_smallest_and_largest_memory_of_the_lc_iii_start() {
    for mb in [LC_III_RAM_MB[0], LC_III_RAM_MB[LC_III_RAM_MB.len() - 1]] {
        let Some((rom, dir)) = fixtures("lciii-ram") else {
            return;
        };
        let mut m = at_the_finder(rom, &dir, mb as usize, sonora_monitor::RGB_13);
        assert_eq!(low(&mut m, TOP_OF_RAM, 4), mb << 20, "{mb} MB");
    }
}

/// Special > Shut Down: the Finder quits and the Mac OS ends at "It is now
/// safe to switch off your Macintosh." on a black screen, as on the real
/// machine, whose power switch is on the back (the Mac OS asks Egret for
/// no power-down). That message's Restart button starts the machine
/// again.
#[test]
fn shut_down_on_the_lc_iii_ends_at_the_switch_off_message_and_restarts() {
    let Some((rom, dir)) = fixtures("lciii-off") else {
        return;
    };
    let mut m = at_the_finder(rom, &dir, 8, sonora_monitor::RGB_13);
    // (The Finder opens its windows first.)
    run(&mut m, 300);
    // Special (the fifth menu) > Shut Down (its last item).
    point_at(&mut m, 230, 9);
    m.mouse_button(true);
    run(&mut m, 10);
    point_at(&mut m, 240, 139);
    m.mouse_button(false);
    // The share of dark pixels in a rectangle of the screen.
    let dark = |m: &MacIIci, x0: usize, y0: usize, x1: usize, y1: usize| {
        let mut px = Vec::new();
        m.color_frame()
            .expect("the Sonora's frame")
            .to_xrgb(&mut px);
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
    assert!(!m.powered_off, "no soft power");
    assert!(
        dark(&m, 0, 260, 640, 480) > 0.95,
        "the black screen after {frames} frames"
    );
    run(&mut m, 60);
    assert!(dark(&m, 110, 100, 460, 180) < 0.2, "the message box");
    // The message's Restart button: the processor's RESET and the ROM
    // starts again, to the Finder.
    let resets = m.bus.resets;
    point_at(&mut m, 497, 188);
    m.mouse_button(true);
    run(&mut m, 5);
    m.mouse_button(false);
    run(&mut m, 120);
    assert!(m.bus.resets > resets, "restarted");
    let mut frames = 0;
    while !m.finder_running() && frames < 8000 {
        m.step_frame();
        frames += 1;
    }
    assert!(m.finder_running(), "the Finder again; pc={:08X}", m.cpu.pc);
    run(&mut m, 120);
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// The start-up chime: the ROM sees the Sonora's sound (version `$BC`)
/// and streams its chord through the FIFOs from the first second; it fades
/// out and the chip falls silent.
#[test]
fn the_lc_iii_plays_its_start_up_chime() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = MacIIci::new_board(Board::LcIII, rom, 4 << 20);
    let mut peaks = Vec::new();
    let mut audio = Vec::new();
    for _ in 0..300 {
        m.step_frame();
        audio.clear();
        m.drain_audio(&mut audio);
        peaks.push(audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0));
    }
    assert!(
        m.bus.asc.fifo_writes > 20_000,
        "the chord went through the FIFOs"
    );
    let loud: Vec<usize> = (0..peaks.len()).filter(|&f| peaks[f] > 2000).collect();
    assert!(loud.len() >= 30, "frames with sound: {loud:?}");
    let (first, last) = (loud[0], loud[loud.len() - 1]);
    assert!(first < 60, "within the first second: {peaks:?}");
    assert!(peaks[first + 2] > peaks[last] * 2, "it fades: {peaks:?}");
    assert!(
        peaks[270..].iter().all(|&p| p < 300),
        "then silence: {peaks:?}"
    );
}

/// The 12-inch monitor (512x384) and the portrait monitor (640x870); the
/// portrait is monochrome, so its picture is grey: the Mac OS gives the
/// grey level on the blue line alone.
#[test]
fn the_lc_iii_starts_on_the_12_inch_and_portrait_monitors() {
    for (monitor, size) in [
        (sonora_monitor::RGB_12, (512, 384)),
        (sonora_monitor::PORTRAIT, (640, 870)),
    ] {
        let Some((rom, dir)) = fixtures("lciii-monitors") else {
            return;
        };
        let m = at_the_finder(rom, &dir, 8, monitor);
        assert_eq!(m.screen_size(), size, "monitor {monitor:#X}");
        let f = m.color_frame().expect("the Sonora's frame");
        assert_eq!((f.width, f.height), size);
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        // The menu bar's row: white, with black text.
        let row = &px[5 * size.0 as usize..6 * size.0 as usize];
        let white = row.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF).count();
        assert!(white > row.len() / 2, "menu bar: {white} white pixels");
        if monitor == sonora_monitor::PORTRAIT {
            assert!(
                px.iter()
                    .all(|&p| (p >> 16) & 0xFF == p & 0xFF && (p >> 8) & 0xFF == p & 0xFF),
                "a grey picture"
            );
        }
    }
}

/// Monitors (System 7.5.3's control panel) sets thousands of colours: the
/// Sonora's 16-bit mode at 640x480.
#[test]
fn monitors_sets_thousands_of_colours_on_the_lc_iii() {
    let Some((rom, dir)) = fixtures("lciii-thousands") else {
        return;
    };
    let mut m = at_the_finder(rom, &dir, 8, sonora_monitor::RGB_13);
    run(&mut m, 300);
    assert_eq!(m.color_frame().map(|f| f.depth), Some(Depth::Bpp8));
    // Apple menu > Control Panels > Monitors.
    point_at(&mut m, 20, 9);
    m.mouse_button(true);
    run(&mut m, 5);
    point_at(&mut m, 90, 132);
    point_at(&mut m, 180, 132);
    run(&mut m, 20);
    point_at(&mut m, 240, 132);
    run(&mut m, 20);
    point_at(&mut m, 240, 283);
    m.mouse_button(false);
    run(&mut m, 300);
    // "Thousands" in its list of depths.
    point_at(&mut m, 610, 189);
    m.mouse_button(true);
    run(&mut m, 5);
    m.mouse_button(false);
    run(&mut m, 300);
    let f = m.color_frame().expect("the Sonora's frame");
    assert_eq!((f.width, f.height, f.depth), (640, 480, Depth::Bpp16));
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let colours: std::collections::HashSet<u32> = px.iter().copied().collect();
    assert!(
        colours.len() > 64,
        "{} colours on the screen",
        colours.len()
    );
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// Names of the mounted volumes (the VCB queue).
fn volumes(m: &mut MacIIci) -> Vec<String> {
    let mut out = Vec::new();
    let mut v = low(m, 0x358, 4);
    for _ in 0..16 {
        if v == 0 {
            break;
        }
        let n = low(m, v + 44, 1);
        out.push(
            (0..n.min(27))
                .map(|i| char::from(low(m, v + 45 + i, 1) as u8))
                .collect(),
        );
        v = low(m, v, 4);
    }
    out
}

/// A floppy put in at the Finder mounts through the `.Sony` hooks (the
/// Quadra 700's driver in this ROM).
#[test]
fn a_floppy_mounts_on_the_lc_iii() {
    let Some((rom, dir)) = fixtures("lciii-floppy") else {
        return;
    };
    let Ok(fd) = mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")) else {
        return;
    };
    let mut m = at_the_finder(rom, &dir, 8, sonora_monitor::RGB_13);
    assert!(m.hle_active(), "the .Sony hooks of ECBBC41C");
    assert!(m.insert_floppy_now(1, fd));
    run(&mut m, 300);
    let names = volumes(&mut m);
    assert!(
        names.iter().any(|v| v == "System Tools"),
        "{names:?}; sectors {:?}; control calls {:?}",
        m.fd_io,
        m.control_log
    );
    assert!(m.fd_io[0][0] > 10, "sectors read: {:?}", m.fd_io);
    assert!(!m.cpu.halted && m.fault().is_none());
}
