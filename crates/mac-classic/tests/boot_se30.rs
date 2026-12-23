//! The Macintosh SE/30, IIx and IIcx (the `97221136` ROM, the GLUE
//! boards): System 7.0.1 from SCSI to the Finder on the SE/30's built-in
//! screen with the ADB keyboard and mouse, a floppy mounted beside the hard
//! disk and a save state restored into a fresh machine; System 6.0.3 and
//! 6.0.8 from a floppy alone; the IIx and IIcx on a NuBus display card; and
//! the ROM's own model check (`BoxFlag`). The disks are read into memory,
//! never written. Release builds only.

use mac_classic::mac2::{Board, MacIIci};
use mac_core::Machine;
use std::path::PathBuf;

fn repo(rel: &str) -> PathBuf {
    mac_core::fixtures::locate(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

const ROM: &str = "roms/68020-68030/MacIIcx_97221136.rom";
const HDA: &str = "disks/System_7.0.1.hda";

fn release_only() -> bool {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return false;
    }
    true
}

/// Run until the Finder is the running application; the frame it was seen.
fn run_to_finder(m: &mut MacIIci, max_frames: u32) -> Option<u32> {
    for frame in 1..=max_frames {
        m.step_frame();
        assert!(m.fault().is_none(), "halted at frame {frame}");
        if m.finder_running() {
            return Some(frame);
        }
    }
    None
}

fn run(m: &mut MacIIci, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// Names of the mounted volumes (the VCB queue).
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

/// The key codes whose bits are set in the Toolbox's `KeyMap` ($174).
fn keymap(m: &MacIIci) -> Vec<u8> {
    (0u8..128)
        .filter(|&k| m.bus.l8(0x174 + u32::from(k >> 3)) & (1 << (k & 7)) != 0)
        .collect()
}

/// `MTemp` ($828): (v, h).
fn mtemp(m: &MacIIci) -> (i16, i16) {
    let w = |a| m.bus.l16(a) as i16;
    (w(0x828), w(0x82A))
}

/// Black and white pixels on the screen.
fn ink(m: &MacIIci) -> (usize, usize) {
    let mut px = Vec::new();
    m.color_frame().expect("a screen").to_xrgb(&mut px);
    (
        px.iter().filter(|&&p| p & 0xFF_FFFF == 0).count(),
        px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF).count(),
    )
}

/// System 7.0.1 from SCSI ID 0 on an 8 MB SE/30: the Finder on the
/// built-in 512x342 screen; keys, the mouse and its button through ADB; a
/// floppy put in at the Finder mounted beside the hard disk; and a save
/// state that a fresh machine runs on from.
#[test]
fn the_se30_boots_system_701_from_scsi_and_takes_the_keyboard_mouse_and_a_floppy() {
    if !release_only() {
        return;
    }
    let (Ok(rom), Ok(hda), Ok(floppy)) = (
        mac_core::fixtures::read(repo(ROM)),
        mac_core::fixtures::read(repo(HDA)),
        mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")),
    ) else {
        return;
    };
    let mut m = MacIIci::new_board(Board::Se30, rom.clone(), 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    let frame = run_to_finder(&mut m, 3000).expect("the Finder from SCSI");
    eprintln!("SE/30 System 7.0.1 Finder at frame {frame}");
    assert_eq!(m.bus.l8(0xCB3), 3, "BoxFlag: the SE/30");
    assert!(m.bus.scsi.blocks_read > 500, "read over SCSI");
    let cf = m.color_frame().expect("the built-in screen");
    assert_eq!((cf.width, cf.height), (512, 342));
    let (black, white) = ink(&m);
    assert!(
        black > 5_000 && white > 5_000,
        "not a desktop: {black} black, {white} white"
    );
    assert_eq!(
        m.bus.l32(0x824) & 0xFF_FFFF,
        0xE0_8040,
        "ScrnBase: the main buffer"
    );

    // Keys: A, then Return, each seen in the KeyMap while down.
    for key in [0x00, 0x24] {
        m.key_event(key, true);
        run(&mut m, 10);
        assert_eq!(keymap(&m), [key], "key {key:02X} down");
        m.key_event(key, false);
        run(&mut m, 10);
        assert!(keymap(&m).is_empty(), "key {key:02X} up");
    }

    // The mouse: the cursor moves right and down, the button reads down
    // and up.
    let t0 = mtemp(&m);
    for _ in 0..30 {
        m.mouse_move(4, 3);
        m.step_frame();
    }
    run(&mut m, 30);
    let t1 = mtemp(&m);
    assert!(t1.0 > t0.0 + 30 && t1.1 > t0.1 + 30, "{t0:?} -> {t1:?}");
    assert_eq!(m.bus.l8(0x172) & 0x80, 0x80, "the button starts up");
    m.mouse_button(true);
    run(&mut m, 20);
    assert_eq!(m.bus.l8(0x172) & 0x80, 0, "the button reads down");
    m.mouse_button(false);
    run(&mut m, 20);
    assert_eq!(m.bus.l8(0x172) & 0x80, 0x80);

    // An 800K floppy put in at the Finder mounts beside the hard disk.
    assert!(m.insert_floppy_now(1, floppy));
    run(&mut m, 300);
    let vols = volumes(&m);
    assert!(vols.iter().any(|v| v == "System Tools"), "{vols:?}");
    assert!(m.fd_io[0][0] > 10, "sectors read: {:?}", m.fd_io);

    // Save, restore into a fresh machine, and run on to the same picture.
    let state = m.save_state();
    run(&mut m, 60);
    let mut r = MacIIci::new_board(Board::Se30, rom, 8 << 20);
    r.load_state(&state).expect("the state loads");
    assert_eq!(r.board(), Board::Se30);
    run(&mut r, 60);
    assert!(r.finder_running());
    assert_eq!(volumes(&r), volumes(&m));
    let (mut a, mut b) = (Vec::new(), Vec::new());
    m.color_frame().unwrap().to_xrgb(&mut a);
    r.color_frame().unwrap().to_xrgb(&mut b);
    assert!(a == b, "the restored machine diverged");
}

/// System 6.0.3 (800K) and 6.0.8 (1.44 MB) from the internal floppy
/// drive alone: the ROM waits for a SCSI disk first, then starts from the
/// floppy through the `.Sony` driver.
#[test]
fn the_se30_boots_system_6_from_a_floppy() {
    if !release_only() {
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(repo(ROM)) else {
        return;
    };
    for disk in ["disks/System_6.0.3.dsk", "disks/System_6.0.8.dsk"] {
        let Ok(image) = mac_core::fixtures::read(repo(disk)) else {
            continue;
        };
        let mut m = MacIIci::new_board(Board::Se30, rom.clone(), 4 << 20);
        assert!(m.hle_active(), "the .Sony hooks of 97221136");
        assert!(m.mount_floppy(image, false));
        let frame = run_to_finder(&mut m, 4000).unwrap_or_else(|| panic!("{disk}: no Finder"));
        eprintln!("SE/30 {disk}: Finder at frame {frame}");
        assert!(m.fd_io[0][0] > 50, "{disk}: sectors read {:?}", m.fd_io);
        let (black, white) = ink(&m);
        assert!(black > 5_000 && white > 5_000, "{disk}: {black}/{white}");
    }
}

/// The IIx and IIcx have no built-in video: with the Anubus card in slot
/// $9 the ROM's Slot Manager opens its driver and System 7.0.1 runs on it.
/// The ROM tells the three machines apart by `BoxFlag`.
#[test]
fn the_iix_and_iicx_run_the_finder_on_a_nubus_display_card() {
    if !release_only() {
        return;
    }
    let (Ok(rom), Ok(hda)) = (
        mac_core::fixtures::read(repo(ROM)),
        mac_core::fixtures::read(repo(HDA)),
    ) else {
        return;
    };
    for (board, box_flag) in [(Board::Iix, 1), (Board::Iicx, 2)] {
        let mut m = MacIIci::new_board(board, rom.clone(), 8 << 20);
        assert!(m.color_frame().is_none(), "{board:?}: no screen of its own");
        assert!(m.install_card("9", "anubus-gfx", 1024));
        m.bus.scsi.attach_disk(0, hda.clone());
        let frame = run_to_finder(&mut m, 3000).unwrap_or_else(|| panic!("{board:?}: no Finder"));
        eprintln!("{board:?} Finder at frame {frame}");
        assert_eq!(m.bus.l8(0xCB3), box_flag, "{board:?}: BoxFlag");
        let cf = m.color_frame().expect("the card's screen");
        assert_eq!((cf.width, cf.height), (640, 480));
        let (black, white) = ink(&m);
        assert!(
            black > 10_000 && white > 10_000,
            "{board:?}: {black}/{white}"
        );
    }
}

/// Larger memories (32 and 128 MB): the GLUE's bank layout passes the
/// ROM's RAM test and System 7.0.1 starts. In 24-bit mode, the start-up
/// default, the system uses the first 8 MB: `BufPtr` sits just below it.
#[test]
fn the_se30_starts_with_32_and_128_mb() {
    if !release_only() {
        return;
    }
    let (Ok(rom), Ok(hda)) = (
        mac_core::fixtures::read(repo(ROM)),
        mac_core::fixtures::read(repo(HDA)),
    ) else {
        return;
    };
    for mb in [32, 128] {
        let mut m = MacIIci::new_board(Board::Se30, rom.clone(), mb << 20);
        m.bus.scsi.attach_disk(0, hda.clone());
        let frame = run_to_finder(&mut m, 3000).unwrap_or_else(|| panic!("{mb} MB: no Finder"));
        eprintln!("SE/30 {mb} MB: Finder at frame {frame}");
        let buf = m.bus.l32(0x10C) & 0xFF_FFFF;
        assert!(
            (0x78_0000..0x80_0000).contains(&buf),
            "{mb} MB: BufPtr {buf:08X}"
        );
    }
}
