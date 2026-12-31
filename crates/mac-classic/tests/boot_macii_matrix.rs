//! The 68030 Macs side by side: SE/30, IIx, IIcx, IIci, IIsi, Classic II,
//! LC II and LC III each start a system from a SCSI disk and are asked the
//! same questions at the Finder: which machine the ROM says it is
//! (`BoxFlag`, from which Gestalt's machine type follows), whether a system
//! error was posted, and whether the keyboard (a key of the numeric keypad,
//! through the board's ADB transceiver or Egret) and the mouse arrive.
//!
//! Skipped when a ROM or disk is absent and in debug builds. The disks are
//! read into memory or copied: the files are never written.

use mac_classic::mac2::{Board, MacIIci};
use mac_core::Machine;

fn repo(rel: &str) -> std::path::PathBuf {
    mac_core::fixtures::locate(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

/// One machine of the matrix.
struct Row {
    board: Board,
    /// The ROM's header checksum, and where the file may be.
    checksum: [u8; 4],
    roms: &'static [&'static str],
    mb: usize,
    /// System 7.5.3 from the sparse disk in place of 7.0.1.
    system_753: bool,
    /// A display card for the machines with no screen of their own.
    card: bool,
    /// `BoxFlag` (`$CB3`) at the Finder. Gestalt's machine type is this
    /// plus 6.
    box_flag: u8,
}

const SHARED: &[&str] = &["roms/68020-68030/MacIIcx_97221136.rom"];

fn rows() -> Vec<Row> {
    let row = |board, checksum, roms, mb, box_flag| Row {
        board,
        checksum,
        roms,
        mb,
        system_753: false,
        card: false,
        box_flag,
    };
    vec![
        row(Board::Se30, [0x97, 0x22, 0x11, 0x36], SHARED, 8, 3),
        Row {
            card: true,
            ..row(Board::Iix, [0x97, 0x22, 0x11, 0x36], SHARED, 8, 1)
        },
        Row {
            card: true,
            ..row(Board::Iicx, [0x97, 0x22, 0x11, 0x36], SHARED, 8, 2)
        },
        row(
            Board::Iici,
            [0x36, 0x8C, 0xAD, 0xFE],
            &[
                "roms/MacIIci_368CADFE.rom",
                "roms/68020-68030/MacIIci_368CADFE.rom",
            ],
            8,
            5,
        ),
        row(
            Board::Iisi,
            [0x36, 0xB7, 0xFB, 0x6C],
            &[
                "roms/68020-68030/MacIIsi_36B7FB6C.rom",
                "roms/MacIIsi_36B7FB6C.rom",
            ],
            8,
            12,
        ),
        row(
            Board::ClassicII,
            [0x31, 0x93, 0x67, 0x0E],
            &[
                "roms/68020-68030/MacClassicII_3193670E.rom",
                "roms/MacClassicII_3193670E.rom",
            ],
            4,
            17,
        ),
        // The LC II's ROM names it an LC (13); System 7.1 and later correct
        // it to 31, System 7.0.1 does not.
        row(
            Board::LcII,
            [0x35, 0xC2, 0x8F, 0x5F],
            &[
                "roms/68020-68030/MacLCII_35C28F5F.rom",
                "roms/MacLCII_35C28F5F.rom",
            ],
            8,
            13,
        ),
        Row {
            system_753: true,
            ..row(
                Board::LcIII,
                [0xEC, 0xBB, 0xC4, 0x1C],
                &[
                    "roms/68020-68030/MacLCIII_ECBBC41C.rom",
                    "roms/MacLCIII_ECBBC41C.rom",
                ],
                8,
                21,
            )
        },
    ]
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

/// The key codes set in the Toolbox's `KeyMap` (`$174`).
fn keymap(m: &mut MacIIci) -> Vec<u8> {
    (0u8..128)
        .filter(|&k| low(m, 0x174 + u32::from(k >> 3), 1) & (1 << (k & 7)) != 0)
        .collect()
}

/// The pointer (`$830` Mouse): (v, h).
fn pointer(m: &mut MacIIci) -> (i16, i16) {
    (low(m, 0x830, 2) as i16, low(m, 0x832, 2) as i16)
}

/// Call `SysBeep(duration)` from a Toolbox event call in RAM (the program
/// is between Toolbox calls there): the duration and a return to the event
/// call go on the stack and the processor goes to the trap's handler. False
/// when no event call in RAM came.
fn sys_beep(m: &mut MacIIci, duration: u16) -> bool {
    for _ in 0..200 {
        if !m.step_to_event_call(5_000_000) {
            return false;
        }
        if m.cpu.pc < 0x0080_0000 {
            let sp = m.cpu.a[7] - 6;
            m.bus.w32(sp, m.cpu.pc);
            m.bus.w16(sp + 4, duration);
            m.cpu.a[7] = sp;
            m.cpu.pc = m.bus.l32(0xE00 + 4 * 0x1C8);
            return true;
        }
        m.step();
    }
    false
}

/// Run `frames` frames: the FIFO bytes written over them and the loudest
/// output sample.
fn listen(m: &mut MacIIci, frames: u32) -> (u64, u16) {
    let w = m.bus.asc.fifo_writes;
    let mut peak = 0;
    let mut pcm = Vec::new();
    m.drain_audio(&mut pcm);
    for _ in 0..frames {
        m.step_frame();
        pcm.clear();
        m.drain_audio(&mut pcm);
        peak = pcm.iter().map(|s| s.unsigned_abs()).fold(peak, u16::max);
    }
    (m.bus.asc.fifo_writes - w, peak)
}

fn check(row: &Row) -> Result<(), String> {
    let name = format!(
        "{:?} under System {}",
        row.board,
        if row.system_753 { "7.5.3" } else { "7.0.1" }
    );
    let paths: Vec<_> = row.roms.iter().map(|p| repo(p)).collect();
    let Some(rom) = mac_core::fixtures::read_any(&paths).filter(|r| r[..4] == row.checksum) else {
        return Ok(());
    };
    let mut m = MacIIci::new_board(row.board, rom, row.mb << 20);
    m.set_clock_unix(1_000_000_000);
    if row.card && !m.install_card("9", "anubus-gfx", 1024) {
        return Err(format!("{name}: the display card was refused"));
    }
    // Kept until the machine is done with the copy of the disk.
    let _scratch = if row.system_753 {
        let Ok(disk) = mac_core::fixtures::read(repo("disks/Quadra_2047MB_ID1.hda")) else {
            return Ok(());
        };
        if !disk.starts_with(b"MCSPARSE") {
            mac_core::fixtures::skip("Quadra_2047MB_ID1.hda is not a sparse image");
            return Ok(());
        }
        let dir = mac_core::fixtures::ScratchDir::new(&format!("matrix-{:?}", row.board));
        std::fs::write(dir.join("disk.hda"), disk).map_err(|e| e.to_string())?;
        let img = mac_core::sparse::SparseImage::open(&dir.join("disk.hda"))
            .map_err(|e| format!("{name}: {e}"))?;
        m.bus
            .scsi
            .attach_store(0, mac_core::sparse::DiskStore::Sparse(img));
        Some(dir)
    } else {
        let Ok(hda) = mac_core::fixtures::read(repo("disks/System_7.0.1.hda")) else {
            return Ok(());
        };
        m.bus.scsi.attach_disk(0, hda);
        None
    };

    let mut frames = 0;
    while !m.finder_running() && frames < 8000 {
        m.step_frame();
        frames += 1;
    }
    if !m.finder_running() {
        return Err(format!(
            "{name}: no Finder after {frames} frames, pc={:08X}",
            m.cpu.pc
        ));
    }
    run(&mut m, 300);
    if m.cpu.halted || m.fault().is_some() {
        return Err(format!("{name}: stopped at the Finder: {:?}", m.fault()));
    }

    let mut wrong = Vec::new();
    let box_flag = low(&mut m, 0xCB3, 1) as u8;
    if box_flag != row.box_flag {
        wrong.push(format!("BoxFlag {box_flag}, expected {}", row.box_flag));
    }
    // `DSErrCode`: the last system error posted (0 when none was).
    let ds_err = low(&mut m, 0xAF0, 2) as i16;
    if ds_err != 0 {
        wrong.push(format!("system error {ds_err}"));
    }

    // The keypad's 6 and the top row's 6 are two keys.
    for key in [0x58u8, 0x16] {
        m.key_event(key, true);
        run(&mut m, 12);
        let down = keymap(&mut m);
        m.key_event(key, false);
        run(&mut m, 12);
        let up = keymap(&mut m);
        if down != [key] || !up.is_empty() {
            wrong.push(format!("key ${key:02X}: down {down:02X?}, up {up:02X?}"));
        }
    }

    // The mouse: the pointer moves right and down.
    let (v0, h0) = pointer(&mut m);
    for _ in 0..20 {
        m.mouse_move(2, 1);
        run(&mut m, 2);
    }
    run(&mut m, 10);
    let (v1, h1) = pointer(&mut m);
    if h1 <= h0 || v1 <= v0 {
        wrong.push(format!("pointer ({h0},{v0}) to ({h1},{v1})"));
    }

    // Still running after the input, and the tick count advances.
    let t0 = low(&mut m, 0x16A, 4);
    run(&mut m, 60);
    let ticks = low(&mut m, 0x16A, 4).wrapping_sub(t0);
    if !(55..=65).contains(&ticks) {
        wrong.push(format!("{ticks} ticks in 60 frames"));
    }
    if m.cpu.halted || m.fault().is_some() {
        wrong.push(format!("stopped: {:?}", m.fault()));
    }

    // The system's alert sound: the Sound Manager feeds the sound chip at
    // its interrupt, the beep is heard and ends in silence.
    if !sys_beep(&mut m, 1) {
        wrong.push("no event call for SysBeep".into());
    }
    let (fed, peak) = listen(&mut m, 120);
    run(&mut m, 60);
    let (late, tail) = listen(&mut m, 120);
    eprintln!("{name}: beep fed {fed} bytes, peak {peak}; afterwards {late} bytes, peak {tail}");
    if peak < 2000 {
        wrong.push(format!("the alert sound was not heard (peak {peak})"));
    }
    if tail >= 64 {
        wrong.push(format!("no silence after the alert sound (peak {tail})"));
    }
    // System 7.5's Sound Manager plays everything through the FIFOs, at
    // the sound interrupt; System 7.0.1 beeps from the wavetable on the
    // original chip.
    if row.system_753 && fed < 2000 {
        wrong.push(format!("the alert sound fed the FIFO {fed} bytes"));
    }
    if !m.finder_running() || m.cpu.halted || m.fault().is_some() {
        wrong.push(format!("stopped after the beep: {:?}", m.fault()));
    }

    eprintln!(
        "{name}: Finder at frame {frames}, BoxFlag {box_flag} (Gestalt machine type {}), MemTop ${:X}, {} MB fitted",
        u32::from(box_flag) + 6,
        low(&mut m, 0x108, 4),
        row.mb,
    );
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{name}: {}", wrong.join("; ")))
    }
}

fn check_all(rows: &[Row]) {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let failed: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = rows.iter().map(|row| s.spawn(move || check(row))).collect();
        runs.into_iter()
            .filter_map(|r| r.join().expect("a run").err())
            .collect()
    });
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Every 68030 Mac reaches the Finder, says which machine it is, posts no
/// system error, takes the keyboard and the mouse and sounds its alert.
#[test]
fn every_68030_mac_starts_and_names_itself() {
    check_all(&rows());
}

/// The IIci and the IIsi under System 7.5.3, whose Sound Manager feeds the
/// original sound chip's FIFOs until the chip says "full" and then at the
/// sound interrupt, which the RBV passes on. (Without the flag the IIci's
/// fill loop never ended; without the interrupt the IIsi was silent.) The
/// machine type is the same under this system.
#[test]
fn the_iici_and_iisi_sound_their_alert_under_system_7_5_3() {
    let rows: Vec<Row> = rows()
        .into_iter()
        .filter(|r| matches!(r.board, Board::Iici | Board::Iisi))
        .map(|r| Row {
            system_753: true,
            ..r
        })
        .collect();
    check_all(&rows);
}
