//! Macintosh Classic II against its ROM (512 KB, checksum 3193670E).
//! Skipped when the ROM or the disk is absent and in debug builds.
//!
//! The ROM tells the Eagle (a V8) from the IIsi's glue by VIA1 not
//! repeating at `$50F4_0000`, picks the Classic II's entry (box flag 17),
//! jumps to its own address (`$A0_0000`, ending the overlay), sizes RAM
//! through the pseudo-VIA's configuration register, switches the 68030's
//! MMU on and starts System 7.0.1 from SCSI to the Finder on the 512x342
//! screen. A floppy mounts, a state saved to a file carries on, and
//! Special > Shut Down ends in Egret's power-down command. The V8's sound
//! (version `$E8`, FIFO A only) plays the start-up chime and the Finder's
//! beeps, each ending in silence, also after a restart in mid-beep. The
//! disk is read into memory: the file is never written.

use mac_classic::mac2::{Board, MacIIci, CLASSIC_II_RAM_MB};
use mac_core::{Machine, PixelFormat};

fn repo(rel: &str) -> std::path::PathBuf {
    mac_core::fixtures::locate(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

fn rom() -> Option<Vec<u8>> {
    mac_core::fixtures::read_any(&[
        repo("roms/68020-68030/MacClassicII_3193670E.rom"),
        repo("roms/MacClassicII_3193670E.rom"),
        repo("Macintosh/ROM/68K/512k/Mac Classic II.rom"),
    ])
    // A file of this name in some collections holds the IIci's ROM.
    .filter(|r| r.len() == 0x8_0000 && r[..4] == [0x31, 0x93, 0x67, 0x0E])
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

/// A Classic II with `mb` megabytes at the Finder of System 7.0.1, or
/// `None` (said) without the ROM or the disk.
fn at_the_finder(mb: usize) -> Option<MacIIci> {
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
    let mut m = MacIIci::new_board(Board::ClassicII, rom, mb << 20);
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
fn system_7_0_1_starts_on_the_classic_ii() {
    let Some(mut m) = at_the_finder(4) else {
        return;
    };
    assert_eq!(m.board(), Board::ClassicII);
    assert_eq!(low(&mut m, 0xCB3, 1), 17, "BoxFlag: the Classic II");
    assert!(!m.bus.overlay());
    assert!(m.bus.scsi.blocks_read > 500);
    assert!(m.bus.egret.autopoll, "the ROM asked Egret to poll the bus");
    // The screen: 512x342 at one bit a pixel, the menu bar's white over
    // the desktop's grey.
    assert_eq!(m.screen_size(), (512, 342));
    let fb = m.framebuffer();
    assert_eq!(
        (fb.width, fb.height, fb.format),
        (512, 342, PixelFormat::Mono1)
    );
    let stride = fb.stride as usize;
    let ones = |row: usize| {
        fb.data[row * stride..row * stride + 64]
            .iter()
            .map(|b| b.count_ones())
            .sum::<u32>()
    };
    assert!(ones(5) < 120, "menu bar row: {}", ones(5));
    assert!(ones(300) > 150, "desktop row: {}", ones(300));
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

/// Each memory size the machine takes is all there for the Mac OS: its
/// top buffers (`BufPtr`, `$10C`) are just under the top of RAM. (`MemTop`
/// reads half the memory at the Finder.)
#[test]
fn every_memory_size_of_the_classic_ii_starts() {
    for mb in CLASSIC_II_RAM_MB {
        let Some(mut m) = at_the_finder(mb as usize) else {
            return;
        };
        let top = low(&mut m, 0x10C, 4);
        let want = mb << 20;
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

/// A floppy put in at the Finder mounts (the `.Sony` hooks are the IIci's,
/// at the same addresses in this ROM), and a state saved to a file there
/// loads into another Classic II and runs on.
#[test]
fn a_floppy_mounts_on_the_classic_ii_and_a_saved_state_carries_on() {
    let dir = mac_core::fixtures::ScratchDir::new("classic2-state");
    let Some(mut m) = at_the_finder(4) else {
        return;
    };
    let Ok(fd) = mac_core::fixtures::read(repo("disks/System_6.0.3.dsk")) else {
        return;
    };
    assert!(m.hle_active(), "the .Sony hooks of 3193670E");
    assert!(m.insert_floppy_now(1, fd));
    run(&mut m, 200);
    let names = volumes(&mut m);
    assert!(names.iter().any(|v| v == "System Tools"), "{names:?}");
    assert!(m.fd_io[0][0] > 10, "sectors read: {:?}", m.fd_io);
    let path = dir.join("classic2.state");
    std::fs::write(&path, m.save_state()).expect("write the state");
    let rom = m.bus.rom.clone();
    let mut back = MacIIci::new_board(Board::ClassicII, rom, 4 << 20);
    back.load_state(&std::fs::read(&path).expect("read the state"))
        .expect("the state loads");
    assert_eq!((back.board(), back.cpu.pc), (Board::ClassicII, m.cpu.pc));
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
fn shut_down_on_the_classic_ii_powers_off_through_egret() {
    let Some(mut m) = at_the_finder(4) else {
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

/// Call `SysBeep(duration)` from a Toolbox event call in RAM (the program
/// is between Toolbox calls; the registers a Pascal call may change are
/// free there): the duration and a return to the event call go on the
/// stack and the processor goes to the handler in the Toolbox table
/// (`$E00`). The frames that follow run it. False when no event call in RAM
/// came.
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

/// Run `frames` frames: the FIFO bytes written over them, the loudest
/// output sample, and how many frames ended with the sound interrupt
/// raised and enabled at the pseudo-VIA (flag and enable bit 4), so taken
/// at level 2. (The processor's level at a frame's end says nothing: it
/// falls in the vertical blanking, a slot interrupt at the same level.)
fn listen(m: &mut MacIIci, frames: u32) -> (u64, u16, u32) {
    let w = m.bus.asc.fifo_writes;
    let (mut peak, mut held) = (0, 0);
    let mut pcm = Vec::new();
    // What earlier frames left unplayed is not part of these.
    m.drain_audio(&mut pcm);
    for _ in 0..frames {
        m.step_frame();
        pcm.clear();
        m.drain_audio(&mut pcm);
        peak = pcm.iter().map(|s| s.unsigned_abs()).fold(peak, u16::max);
        held += u32::from(m.bus.asc.irq() && m.bus.rbv.ier & 0x10 != 0);
    }
    (m.bus.asc.fifo_writes - w, peak, held)
}

/// A beep at the Finder: FIFO A is fed, it sounds, and then the writes stop,
/// the output is silent and the sound chip's interrupt does not hold the
/// processor.
fn beeps_and_falls_silent(m: &mut MacIIci, when: &str) {
    assert!(sys_beep(m, 1), "{when}: no event call for SysBeep");
    let (writes, peak, _) = listen(m, 30);
    assert!(
        writes > 2000,
        "{when}: the beep fed FIFO A ({writes} bytes)"
    );
    assert!(peak > 4000, "{when}: the beep was heard (peak {peak})");
    run(m, 30);
    let (writes, peak, held) = listen(m, 120);
    assert_eq!(writes, 0, "{when}: the Sound Manager stopped feeding");
    assert!(peak < 64, "{when}: silence after the beep (peak {peak})");
    assert!(
        held < 60,
        "{when}: the sound interrupt held in {held} of 120 frames"
    );
    assert_eq!(m.bus.asc.fifo_len(0), 0, "{when}: FIFO A drained");
    assert!(m.finder_running() && !m.cpu.halted && m.fault().is_none());
}

/// The start-up chime: the ROM sees the V8's sound (version `$E8`) and
/// computes its chord into FIFO A with interrupts masked, filling it until
/// the status says full; the chord fades, the writes stop and the chip
/// falls silent (it once never ended: the status had no "full").
#[test]
fn the_classic_ii_chimes_through_the_v8_and_falls_silent() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Some(rom) = rom() else {
        return;
    };
    let mut m = MacIIci::new_board(Board::ClassicII, rom, 4 << 20);
    assert_eq!(m.bus.asc.read(0x800), mac_devices::asc::V8_VERSION);
    let (writes, peak, _) = listen(&mut m, 180);
    assert!(writes > 20_000, "the chime streamed ({writes} bytes)");
    assert!(peak > 4000, "the chime was heard (peak {peak})");
    let (writes, peak, _) = listen(&mut m, 60);
    assert_eq!(writes, 0, "the chime ended");
    assert!(peak < 64, "silence after the chime (peak {peak})");
    assert!(!m.cpu.halted && m.fault().is_none());
}

/// System beeps at the Finder through the Sound Manager: each feeds FIFO A
/// at the sound interrupt, sounds, and ends in silence with the interrupt
/// let go; a second beep plays as the first did (nothing latched). A
/// restart in the middle of a beep (the reset line, as from the desktop's
/// Reset) starts the machine clean: the chime plays and ends again, the
/// Finder comes back and beeps still work.
#[test]
fn system_beeps_on_the_classic_ii_end_in_silence_also_after_a_restart_mid_beep() {
    let Some(mut m) = at_the_finder(4) else {
        return;
    };
    let (writes, peak, _) = listen(&mut m, 60);
    assert_eq!(writes, 0, "quiet at the Finder");
    assert!(peak < 64, "silent at the Finder (peak {peak})");
    beeps_and_falls_silent(&mut m, "first beep");
    beeps_and_falls_silent(&mut m, "second beep");
    // Cut a beep off with the reset line.
    assert!(sys_beep(&mut m, 1));
    run(&mut m, 3);
    assert!(m.bus.asc.fifo_len(0) > 0, "the beep was playing");
    Machine::reset(&mut m);
    assert_eq!(m.bus.asc.fifo_len(0), 0, "the reset emptied FIFO A");
    assert!(!m.bus.asc.irq(), "and dropped the sound interrupt");
    let (writes, peak, _) = listen(&mut m, 180);
    assert!(writes > 20_000 && peak > 4000, "the chime again");
    let (writes, peak, _) = listen(&mut m, 60);
    assert!(writes == 0 && peak < 64, "and its end");
    let mut frames = 0;
    while !m.finder_running() && frames < 6000 {
        m.step_frame();
        frames += 1;
    }
    assert!(m.finder_running(), "the Finder again; pc={:08X}", m.cpu.pc);
    run(&mut m, 300);
    let (writes, peak, _) = listen(&mut m, 60);
    assert!(writes == 0 && peak < 64, "quiet at the Finder again");
    beeps_and_falls_silent(&mut m, "beep after the restart");
}
