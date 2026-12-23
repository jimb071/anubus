//! Macintosh Quadra 650 and Quadra 800 (the Wombat board) against their ROM
//! (`MacQuadra650_F1ACAD13.rom`, 1 MB, the same image on both machines), and
//! the Centris 650, Centris 610 and Quadra 610 on the same board and ROM.
//! Skipped when the ROM or a disk is absent and in debug builds.

use mac_classic::quadra700::{
    wombat_ram_sizes_mb, Quadra700, Wombat, PRAM_32BIT, PRAM_MM_FLAGS, WOMBAT_MAC,
};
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
    mac_core::fixtures::read_any(&[
        root().join("roms/68040/MacQuadra650_F1ACAD13.rom"),
        root().join("roms/68040/Quadra650_F1ACAD13.rom"),
    ])
    .filter(|r| r.len() == 0x10_0000)
}

fn system_7_5_3() -> Option<Vec<u8>> {
    mac_core::fixtures::read(root().join(
        "disks/Macintosh/System Software (extracted)/Installed Base Images/System 7.5.3 - IIci 80MB.hda",
    ))
    .ok()
}

fn floppy(name: &str) -> Option<Vec<u8>> {
    mac_core::fixtures::read(root().join("disks/Macintosh/System Software").join(name)).ok()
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

/// Run until the Finder is the current application (and a little longer).
fn to_finder(m: &mut Quadra700, what: &str, limit: u32) {
    let mut frames = 0;
    while app_name(m) != "Finder" && frames < limit {
        m.step_frame();
        frames += 1;
    }
    assert_eq!(
        app_name(m),
        "Finder",
        "{what}: no Finder after {frames} frames"
    );
    run(m, 120);
    assert!(!m.cpu.halted && m.fault().is_none(), "{what}");
}

fn at_finder(model: Wombat, mb: usize, disk: Vec<u8>) -> Quadra700 {
    let rom = rom().expect("checked by the caller");
    let mut m = Quadra700::new_wombat(rom, mb << 20, model);
    m.attach_scsi_disk(0, disk);
    to_finder(&mut m, &format!("{} with {mb} MB", model.name()), 5000);
    m
}

/// The box flag (`$CB3`), which Gestalt's machine type is built from.
fn box_flag(m: &mut Quadra700) -> u8 {
    m.bus.read8(0xCB3)
}

/// `BufPtr` ($10C), the top of usable memory as the OS sees it.
fn buf_ptr(m: &mut Quadra700) -> u32 {
    m.bus.read32(0x10C)
}

/// One ROM serves both machines: it tells them apart by the board ID on
/// VIA1 port A, sizes the djMEMC banks and packs them, and finds the
/// DAFB II (version 3) for its built-in video.
#[test]
fn the_shared_rom_tells_the_quadra_650_from_the_quadra_800() {
    let Some(rom) = rom() else { return };
    for (model, flag) in [(Wombat::Quadra800, 29), (Wombat::Quadra650, 30)] {
        let mut m = Quadra700::new_wombat(rom.clone(), 24 << 20, model);
        assert_eq!(m.wombat(), Some(model));
        assert_eq!(m.hz(), 33_000_000);
        run(&mut m, 600);
        assert!(!m.cpu.halted && m.fault().is_none(), "{model:?}");
        assert_eq!(box_flag(&mut m), flag, "{model:?} box flag");
        assert_eq!(m.bus.read8(0x12F), 4, "{model:?}: CPUFlag says 68040");
        assert_eq!(m.bus.read32(0xF980_002C) >> 9 & 7, 3, "DAFB II");
        assert!(m.bus.wombat.packed, "{model:?}: banks packed");
        // 8 MB on the board and a 16 MB SIMM: all of it in one run.
        assert_eq!(m.bus.wombat.banks, vec![8 << 20, 16 << 20]);
        // The grey desktop pattern without a disk: the screen is drawn.
        let f = m.color_frame().expect("a colour frame");
        assert_eq!((f.width, f.height), (640, 480));
    }
}

/// The ROM's ProductInfo table has a record for each machine of the board
/// (mask `$56` on VIA1 port A): each one's board ID gives its own box flag
/// (Gestalt less 6), and the 610s' 4 MB on the board and one SIMM are sized
/// and packed like the others' 8.
#[test]
fn the_shared_rom_tells_every_wombat_machine_by_its_board_id() {
    let Some(rom) = rom() else { return };
    for model in Wombat::ALL {
        let small = matches!(model, Wombat::Centris610 | Wombat::Quadra610);
        let mb = if small { 12 } else { 24 };
        let mut m = Quadra700::new_wombat(rom.clone(), mb << 20, model);
        assert_eq!(m.hz(), model.hz());
        assert_eq!(m.cpu.fpu.present, model.has_fpu(), "{model:?}");
        run(&mut m, 600);
        assert!(!m.cpu.halted && m.fault().is_none(), "{model:?}");
        assert_eq!(
            u32::from(box_flag(&mut m)) + 6,
            model.gestalt(),
            "{model:?} box flag"
        );
        assert_eq!(m.bus.read8(0x12F), 4, "{model:?}: CPUFlag says 68040");
        assert!(m.bus.wombat.packed, "{model:?}: banks packed");
        let onboard = model.onboard();
        assert_eq!(
            m.bus.wombat.banks,
            vec![onboard, (mb << 20) as u32 - onboard],
            "{model:?}"
        );
        let f = m.color_frame().expect("a colour frame");
        assert_eq!((f.width, f.height), (640, 480), "{model:?}");
    }
}

/// System 7.5.3 at the Finder on the Centris 610 (a 68LC040: the System's
/// FPU emulation is not needed to start, and its F-line opcodes trap), on
/// the Quadra 610 with all 68 MB of its two SIMMs, and on the Centris 650.
#[test]
fn system_7_5_3_reaches_the_finder_on_the_centris_and_the_610s() {
    let Some(_) = rom() else { return };
    let Some(disk) = system_7_5_3() else { return };
    for (model, mb) in [
        (Wombat::Centris610, 8),
        (Wombat::Quadra610, 68),
        (Wombat::Centris650, 16),
    ] {
        let mut m = at_finder(model, mb, disk.clone());
        assert_eq!(u32::from(box_flag(&mut m)) + 6, model.gestalt());
        // 32-bit mode is off on this disk: the 24-bit space shows 8 MB.
        let top = buf_ptr(&mut m);
        assert!(
            top > 4 << 20 && top <= 8 << 20,
            "{model:?}: BufPtr {top:#x}"
        );
        assert_eq!(m.cpu.fpu.present, model.has_fpu());
    }
}

/// The first revision of the ROM, `F1A6F343` (February 1993, the Centris
/// 610 and 650 and the first Quadra 800s), has the same ProductInfo records
/// as `F1ACAD13`: it starts all five machines, the Quadra 650 and 610
/// included, each known by its own box flag.
#[test]
fn the_first_rom_revision_starts_every_wombat_machine() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Ok(rom) = mac_core::fixtures::read(
        root().join("roms/68040/MacQuadra800-Centris610-650_F1A6F343.rom"),
    ) else {
        return;
    };
    assert_eq!(rom[..4], [0xF1, 0xA6, 0xF3, 0x43], "the first revision");
    let Some(disk) = system_7_5_3() else { return };
    for model in Wombat::ALL {
        let mb = if model.onboard() == 4 << 20 { 8 } else { 16 };
        let mut m = Quadra700::new_wombat(rom.clone(), mb << 20, model);
        m.attach_scsi_disk(0, disk.clone());
        to_finder(&mut m, model.name(), 5000);
        assert_eq!(
            u32::from(box_flag(&mut m)) + 6,
            model.gestalt(),
            "{}",
            model.name()
        );
        assert!(m.bus.wombat.packed, "{}: banks packed", model.name());
    }
}

/// A program that asks Gestalt for the FPU (`'fpu '`) is told there is
/// none on the Centris 610's 68LC040 and the 68040's own on the Centris 650,
/// so a program built for the FPU refuses to start rather than trapping on
/// its first floating-point opcode. Apple's System carries no FPU emulator
/// for the 68LC040 (that was third-party software, such as SoftwareFPU).
#[test]
fn gestalt_tells_a_program_the_centris_610_has_no_fpu() {
    let Some(_) = rom() else { return };
    let Some(disk) = system_7_5_3() else { return };
    const FPU: u32 = u32::from_be_bytes(*b"fpu ");
    for (model, mb, want) in [(Wombat::Centris610, 8, 0), (Wombat::Centris650, 16, 3)] {
        let mut m = at_finder(model, mb, disk.clone());
        let answer = m.guest_gestalt(FPU, 20_000_000);
        assert_eq!(answer, Some((0, want)), "{}: Gestalt 'fpu '", model.name());
    }
}

#[test]
fn the_memory_sizes_offered_are_the_board_and_up_to_four_simms() {
    let sizes = wombat_ram_sizes_mb(Wombat::Quadra800);
    assert_eq!(sizes.first(), Some(&8));
    assert_eq!(sizes.last(), Some(&136));
    assert!(sizes.contains(&40) && sizes.contains(&72));
    assert!(!sizes.contains(&100), "100 MB would need five SIMMs");
}

/// System 7.5.3 at the Finder on the Quadra 800 with 40 MB (8 + 32): the
/// keyboard, the mouse and the clock work.
#[test]
fn system_7_5_3_runs_on_the_quadra_800_with_its_keyboard_mouse_and_clock() {
    let (Some(_), Some(disk)) = (rom(), system_7_5_3()) else {
        return;
    };
    let rom = rom().unwrap();
    let mut m = Quadra700::new_wombat(rom, 40 << 20, Wombat::Quadra800);
    // 2026-01-01 00:00:00 UTC.
    m.set_clock_unix(1_767_225_600);
    m.attach_scsi_disk(0, disk);
    to_finder(&mut m, "7.5.3", 5000);
    assert_eq!(box_flag(&mut m), 29);
    assert_eq!(m.bus.read16(0x15A), 0x0753, "SysVersion");
    // The clock: Time ($20C) is the chip's seconds, ticking.
    let t0 = m.bus.read32(0x20C);
    let expect = 1_767_225_600u32.wrapping_add(2_082_844_800);
    assert!(t0 >= expect && t0 < expect + 600, "Time {t0}");
    run(&mut m, 130);
    assert!(m.bus.read32(0x20C) > t0, "the clock ticks");
    // The keyboard: KeyMap ($174) follows a key held and let go ('A').
    m.key_event(0x00, true);
    run(&mut m, 10);
    assert_eq!(m.bus.read32(0x174) >> 24, 0x01, "A is down");
    m.key_event(0x00, false);
    run(&mut m, 10);
    assert_eq!(m.bus.read32(0x174), 0, "A is up");
    // The mouse: MTemp ($828, vertical first) and RawMouse ($82C) follow.
    let before = (m.bus.read16(0x828) as i16, m.bus.read16(0x82A) as i16);
    for _ in 0..30 {
        m.mouse_move(5, 3);
        m.step_frame();
    }
    run(&mut m, 30);
    let after = (m.bus.read16(0x828) as i16, m.bus.read16(0x82A) as i16);
    assert!(
        after.0 > before.0 + 20 && after.1 > before.1 + 20,
        "{before:?} -> {after:?}"
    );
    assert_eq!(m.bus.read32(0x82C), m.bus.read32(0x828));
    // The desktop is drawn in colour.
    let f = m.color_frame().expect("a colour frame");
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    let white = px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_FFFF).count();
    assert!(white > 10_000 && white < px.len() - 10_000, "{white} white");
}

/// 136 MB, the most the board takes (8 + 4 × 32): in 32-bit mode, switched
/// on through the guest's own `_WriteXPRam`, all of it is in use after a
/// restart.
#[test]
fn the_quadra_800_uses_136_mb_in_32_bit_mode() {
    let (Some(_), Some(disk)) = (rom(), system_7_5_3()) else {
        return;
    };
    let mut m = at_finder(Wombat::Quadra800, 136, disk);
    assert_eq!(m.bus.wombat.banks.len(), 5);
    assert!(m.bus.wombat.packed);
    assert!(!m.addressing_32bit());
    assert!(buf_ptr(&mut m) < 0x0100_0000);
    let mut flags = [0u8];
    assert_eq!(m.guest_xpram(false, 0x8A, &mut flags, 20_000_000), Some(0));
    flags[0] |= PRAM_32BIT;
    assert_eq!(m.guest_xpram(true, 0x8A, &mut flags, 20_000_000), Some(0));
    assert_eq!(m.pram()[PRAM_MM_FLAGS] & PRAM_32BIT, PRAM_32BIT);
    m.reset();
    m.bus.ram[0x910] = 0;
    to_finder(&mut m, "after the restart", 5000);
    assert!(m.addressing_32bit(), "MMU32Bit after the restart");
    let top = buf_ptr(&mut m);
    assert!(top > 0x0800_0000, "BufPtr {top:08X}");
}

/// A state saved at the Finder on the Quadra 650 comes back on a new
/// Quadra 650 and runs on, through a restart. A Quadra 800 or a Quadra 700
/// refuses it.
#[test]
fn a_quadra_650_state_loads_and_restarts_and_other_models_refuse_it() {
    let (Some(rom), Some(disk)) = (rom(), system_7_5_3()) else {
        return;
    };
    let mut m = at_finder(Wombat::Quadra650, 24, disk);
    assert_eq!(box_flag(&mut m), 30);
    let state = m.save_state();

    let mut back = Quadra700::new_wombat(rom.clone(), 24 << 20, Wombat::Quadra650);
    back.load_state(&state).expect("the state loads");
    assert_eq!(back.save_state(), state, "the same state saved again");
    run(&mut back, 120);
    assert_eq!(app_name(&mut back), "Finder");
    assert!(!back.cpu.halted && back.fault().is_none());
    // The restart starts the ROM over on the loaded board.
    back.reset();
    back.bus.ram[0x910] = 0;
    to_finder(&mut back, "the restored machine's restart", 5000);
    assert_eq!(box_flag(&mut back), 30);

    let mut q800 = Quadra700::new_wombat(rom.clone(), 24 << 20, Wombat::Quadra800);
    assert!(q800.load_state(&state).is_err(), "a Quadra 800 refuses it");
    let mut q700 = Quadra700::new(rom, 24 << 20);
    assert!(q700.load_state(&state).is_err(), "a Quadra 700 refuses it");
}

/// The System 7.6 boot floppy and the System 7.5 Disk Tools floppy start the
/// Quadra 650 by themselves, through the SWIM.
#[test]
fn the_quadra_650_starts_from_7_6_and_7_5_floppies() {
    let Some(rom) = rom() else { return };
    for name in [
        "Boot Disks/System 7.6.dsk",
        "Apple Mac OS 7.5 (3.5-1.44mb)/SSW750_DiskTools.img",
    ] {
        let Some(disk) = floppy(name) else { continue };
        let mut m = Quadra700::new_wombat(rom.clone(), 16 << 20, Wombat::Quadra650);
        assert!(m.mount_floppy(disk, false));
        to_finder(&mut m, name, 5000);
        assert!(m.fd_io[0][0] > 0, "{name}: sectors read {:?}", m.fd_io);
    }
}

/// System 7.1 has no support for these machines without the System
/// Enabler 040 (which the Disk Tools floppy lacks): it shows its "will not
/// work on this Macintosh" alert and never starts the Finder.
#[test]
fn system_7_1_refuses_the_quadra_650_without_its_enabler() {
    let Some(rom) = rom() else { return };
    let Some(disk) = floppy("Apple Mac OS 7.1 (3.5-1.44mb)/Disk Tools.img") else {
        return;
    };
    let mut m = Quadra700::new_wombat(rom, 16 << 20, Wombat::Quadra650);
    assert!(m.mount_floppy(disk, false));
    run(&mut m, 3000);
    assert!(m.fd_io[0][0] > 0, "the floppy was read");
    assert_ne!(app_name(&mut m), "Finder");
    assert!(!m.cpu.halted, "an alert, not a crash");
}

/// Mac OS 8.1 (a bare HFS volume behind Apple's SCSI driver) on the
/// Quadra 800.
#[test]
fn mac_os_8_1_reaches_the_finder_on_the_quadra_800() {
    let Some(_) = rom() else { return };
    let (Ok(hfv), Ok(driver)) = (
        mac_core::fixtures::read(root().join("disks/Macintosh/Volumes/Mac OS 8.1.hfv")),
        mac_core::fixtures::read(root().join("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    let disk = mac_core::hda::ensure_partitioned(&hfv, Some(&driver)).expect("wrapped");
    let mut m = at_finder(Wombat::Quadra800, 32, disk);
    assert_eq!(m.bus.read16(0x15A), 0x0810, "SysVersion");
}

/// Mac OS 8.1 on the Centris 650, the Centris 610 (a 68LC040, no FPU) and
/// the Quadra 610, then 32-bit mode switched on as the Memory control panel
/// does it and the machine restarted: all their memory is seen.
#[test]
fn mac_os_8_1_and_32_bit_mode_on_the_centris_and_the_610s() {
    let Some(_) = rom() else { return };
    let (Ok(hfv), Ok(driver)) = (
        mac_core::fixtures::read(root().join("disks/Macintosh/Volumes/Mac OS 8.1.hfv")),
        mac_core::fixtures::read(root().join("disks/apple_scsi_driver.bin")),
    ) else {
        return;
    };
    let disk = mac_core::hda::ensure_partitioned(&hfv, Some(&driver)).expect("wrapped");
    for (model, mb) in [
        (Wombat::Centris650, 24),
        (Wombat::Centris610, 20),
        (Wombat::Quadra610, 36),
    ] {
        let mut m = at_finder(model, mb, disk.clone());
        let what = model.name();
        assert_eq!(m.bus.read16(0x15A), 0x0810, "{what}: SysVersion");
        assert_eq!(u32::from(box_flag(&mut m)) + 6, model.gestalt(), "{what}");
        assert_eq!(m.cpu.fpu.present, model.has_fpu(), "{what}");
        // The Finder of 8.1 is still busy for some 25 million instructions
        // after it starts: its first event call comes later than 7.5.3's.
        let mut flags = [0u8];
        let read = m.guest_xpram(false, 0x8A, &mut flags, 200_000_000);
        assert_eq!(read, Some(0), "{what}: _ReadXPRam");
        if flags[0] & PRAM_32BIT == 0 {
            flags[0] |= PRAM_32BIT;
            let wrote = m.guest_xpram(true, 0x8A, &mut flags, 200_000_000);
            assert_eq!(wrote, Some(0), "{what}: _WriteXPRam");
            m.reset();
            m.bus.ram[0x910] = 0;
            to_finder(&mut m, &format!("{what} after the restart"), 5000);
        }
        assert!(m.addressing_32bit(), "{what}: MMU32Bit");
        let top = buf_ptr(&mut m);
        assert!(
            top > ((mb - 4) << 20) as u32 && top <= (mb << 20) as u32,
            "{what}: BufPtr {top:08X} with {mb} MB"
        );
    }
}

/// The built-in Ethernet: the ROM's `.ENET` driver for the Sonic opens
/// (it runs the chip's loopback self-tests, timed by the Sonic's own
/// timer), reports the PROM's address, sends an ARP request out to the
/// host's network and reads the reply.
#[test]
fn the_built_in_ethernet_sends_and_receives_through_the_host_network() {
    let (Some(_), Some(disk)) = (rom(), system_7_5_3()) else {
        return;
    };
    let rom = rom().unwrap();
    let mut m = Quadra700::new_wombat(rom, 16 << 20, Wombat::Quadra800);
    let mut nat = mac_devices::slirp::Nat::new();
    nat.host_only = true;
    m.nat = Some(nat);
    m.attach_scsi_disk(0, disk);
    to_finder(&mut m, "7.5.3", 5000);
    const MAX: u32 = 20_000_000;
    let set_ptr =
        |at: u32, pb: &mut [u8], off: usize| pb[off..off + 4].copy_from_slice(&at.to_be_bytes());

    // _SlotManager sNextTypeSRsrc: category network (4), type Ethernet (1).
    let mut sp = [0u8; 56];
    sp[40..42].copy_from_slice(&4u16.to_be_bytes());
    sp[42..44].copy_from_slice(&1u16.to_be_bytes());
    sp[48] = 3;
    let (res, sp, _) = m
        .guest_pb_call(0xA06E, 0x15, &sp, &[], |_, _, _| {}, MAX)
        .expect("ran");
    assert_eq!(res, 0, "sNextTypeSRsrc");
    let (slot, id) = (sp[49], sp[50]);
    assert_eq!((slot, id), (0, 0xFD), "the built-in Ethernet's sResource");

    // OpenSlot ($A200) on it, by the driver's name.
    let mut block = [0u8; 40];
    block[34] = slot;
    block[35] = id;
    let name = b"\x05.ENET";
    let (res, pb, _) = m
        .guest_pb_call(
            0xA200,
            0,
            &block,
            name,
            |at, pb, _| set_ptr(at, pb, 18),
            MAX,
        )
        .expect("ran");
    assert_eq!(res, 0, "OpenSlot");
    let refnum = i16::from_be_bytes([pb[24], pb[25]]);
    assert!(refnum < 0, "refnum {refnum}");
    let control = |cs: u16| {
        let mut pb = [0u8; 40];
        pb[24..26].copy_from_slice(&refnum.to_be_bytes());
        pb[26..28].copy_from_slice(&cs.to_be_bytes());
        pb
    };

    // ENetGetInfo (252): the station address.
    let mut pb = control(252);
    pb[34..36].copy_from_slice(&18u16.to_be_bytes());
    let (res, _, info) = m
        .guest_pb_call(
            0xA004,
            0,
            &pb,
            &[0u8; 18],
            |at, pb, _| set_ptr(at, pb, 30),
            MAX,
        )
        .expect("ran");
    assert_eq!(res, 0, "GetInfo");
    assert_eq!(info[..6], WOMBAT_MAC, "the PROM's address");
    assert_eq!(
        m.bus.wombat.sonic.stations(),
        vec![WOMBAT_MAC],
        "in the CAM"
    );

    // ENetAttachPH (247): ARP, no handler (ENetRead takes the frames).
    let mut pb = control(247);
    pb[28..30].copy_from_slice(&0x0806u16.to_be_bytes());
    let (res, _, _) = m
        .guest_pb_call(0xA004, 0, &pb, &[], |_, _, _| {}, MAX)
        .expect("ran");
    assert_eq!(res, 0, "AttachPH");

    // ENetWrite (249): an ARP request for the gateway, 10.0.2.2.
    let mut frame = vec![0xFF; 6];
    frame.extend_from_slice(&WOMBAT_MAC);
    frame.extend_from_slice(&[0x08, 0x06, 0, 1, 8, 0, 6, 4, 0, 1]);
    frame.extend_from_slice(&WOMBAT_MAC);
    frame.extend_from_slice(&[10, 0, 2, 15, 0, 0, 0, 0, 0, 0, 10, 0, 2, 2]);
    let flen = frame.len() as u16;
    // The write data structure (length, pointer, then 0) and the frame.
    let mut data = vec![0u8; 16];
    data.extend_from_slice(&frame);
    let (res, _, _) = m
        .guest_pb_call(
            0xA004,
            0,
            &control(249),
            &data,
            |at, pb, buf| {
                set_ptr(at, pb, 30);
                buf[0..2].copy_from_slice(&flen.to_be_bytes());
                buf[2..6].copy_from_slice(&(at + 16).to_be_bytes());
            },
            MAX,
        )
        .expect("ran");
    assert_eq!(res, 0, "Write");

    // ENetRead (250): the gateway's ARP reply.
    let mut pb = control(250);
    pb[28..30].copy_from_slice(&0x0806u16.to_be_bytes());
    pb[34..36].copy_from_slice(&128u16.to_be_bytes());
    let (res, out, reply) = m
        .guest_pb_call(
            0xA004,
            0,
            &pb,
            &[0u8; 128],
            |at, pb, _| set_ptr(at, pb, 30),
            MAX,
        )
        .expect("ran");
    assert_eq!(res, 0, "Read");
    assert!(u16::from_be_bytes([out[36], out[37]]) >= 42, "frame size");
    assert_eq!(reply[..6], WOMBAT_MAC, "to this station");
    assert_eq!(reply[12..14], [0x08, 0x06], "ARP");
    assert_eq!(reply[20..22], [0, 2], "a reply");
    assert_eq!(reply[28..32], [10, 0, 2, 2], "from the gateway");
    let nat = m.nat.as_ref().unwrap();
    assert!(nat.stats.frames_in >= 1 && nat.stats.frames_out >= 1);
    assert_eq!(m.bus.wombat.sonic.reg(0) & 0x0008, 0x0008, "receiver on");
}
