//! Control video and the RaDACal, without a ROM.

use super::control::{dac, reg, Monitor, BANK, BE_APERTURE};
use super::*;

const REGS: u32 = 0x9400_0000;
const VRAM: u32 = 0x9000_0000;
const BE: u32 = VRAM + BE_APERTURE;

fn le(v: u32) -> u32 {
    v.swap_bytes()
}

/// The board with Control's windows where Open Firmware puts them.
fn board(vram_mb: usize) -> TntBus {
    let mut bus = TntBus::with_vram(8, vram_mb);
    for (r, base) in [(0x14, REGS), (0x18, VRAM)] {
        bus.write32(CHAOS_BASE + 0x80_0000, le(1 << 11 | r));
        bus.write32(CHAOS_BASE + 0xC0_0000, le(base));
    }
    bus
}

fn ctl_write(bus: &mut TntBus, r: usize, v: u32) {
    bus.write32(REGS + 16 * r as u32, le(v));
}

fn ctl_read(bus: &mut TntBus, r: usize) -> u32 {
    le(bus.read32(REGS + 16 * r as u32))
}

fn dac_write(bus: &mut TntBus, r: u32, v: u8) {
    bus.write8(GC_BASE + RADACAL + 16 * r, v);
}

fn dac_read(bus: &mut TntBus, r: u32) -> u8 {
    bus.read8(GC_BASE + RADACAL + 16 * r)
}

fn dac_reg(bus: &mut TntBus, n: u8, v: u8) {
    dac_write(bus, 0, n);
    dac_write(bus, 2, v);
}

/// The registers the Mac OS's driver writes for 640 x 480 at 66.7 Hz on
/// Apple's 13" display (read from a run of the 8500's ROM, at 32 bits),
/// at `depth` with `pitch` bytes a line. At 32 bits pixel 0 is 16 bytes
/// into the frame (`0x210`); at 8 and 16 bits with this pipeline delay
/// (one less than the end of horizontal blanking) it is the frame's
/// first byte (`0x200`).
fn program_640x480(bus: &mut TntBus, depth: usize, pitch: u32) {
    let timing = [
        0x415, 0x412, 0x52, 0x2B, 0x4, 0x418, 0x41A, 0x48, 0x1AE, 0x189, 0x49, 0x1F, 0x1AF, 0x10,
        0xD8, 0x190,
    ];
    for (i, v) in timing.into_iter().enumerate() {
        ctl_write(bus, i + 1, v);
    }
    ctl_write(bus, reg::VRAM_ATTR, 0x11);
    ctl_write(bus, reg::START_ADDR, 0x200);
    ctl_write(bus, reg::PITCH, pitch);
    let code = match depth {
        8 => 0,
        16 => 1,
        _ => 2,
    };
    dac_reg(bus, dac::MISC_CTRL, 0x10 | code << 2);
    ctl_write(bus, reg::CTRL, 0x3B);
}

#[test]
fn control_starts_dark_with_its_registers_clear() {
    let mut bus = board(2);
    assert_eq!(bus.control.vram.len(), BANK);
    assert!(bus.control.vram.iter().all(|b| *b == 0));
    for r in 0..32 {
        let v = ctl_read(&mut bus, r);
        // Monitor sense too: its drivers on and driving every line low.
        assert_eq!(v, 0, "register {r:#x}");
    }
    assert_eq!(bus.control.mode(), None);
    assert_eq!(bus.control.render_xrgb(&mut Vec::new()), None);
    // The RaDACal's ID.
    dac_write(&mut bus, 0, dac::VENDOR_ID);
    assert_eq!(dac_read(&mut bus, 2), dac::RADACAL_ID);
}

#[test]
fn control_s_registers_are_little_endian_and_masked() {
    let mut bus = board(2);
    ctl_write(&mut bus, reg::PITCH, 0xFFFF_FFFF);
    assert_eq!(ctl_read(&mut bus, reg::PITCH), 0x7FE0);
    ctl_write(&mut bus, reg::START_ADDR, 0x1234_5678);
    assert_eq!(ctl_read(&mut bus, reg::START_ADDR), 0x0034_5660);
    // A byte store reaches its lane of the little-endian word.
    bus.write8(REGS + 16 * reg::HPERIOD as u32 + 1, 0x01);
    bus.write8(REGS + 16 * reg::HPERIOD as u32, 0xAE);
    assert_eq!(ctl_read(&mut bus, reg::HPERIOD), 0x1AE);
    // The block of 32 registers repeats through the 4 KB window.
    assert_eq!(
        le(bus.read32(REGS + 0x200 + 16 * reg::HPERIOD as u32)),
        0x1AE
    );
    // The line counter and the interrupt status are read-only.
    ctl_write(&mut bus, reg::VCOUNT, 5);
    ctl_write(&mut bus, reg::INT_STATUS, 4);
    assert_eq!(ctl_read(&mut bus, reg::VCOUNT), 0);
    assert_eq!(ctl_read(&mut bus, reg::INT_STATUS), 0);
}

#[test]
fn the_radacal_loads_and_reads_back_its_colour_table() {
    let mut bus = board(2);
    dac_write(&mut bus, 0, 0x10);
    for i in 0..6u8 {
        dac_write(&mut bus, 3, 0x20 + i);
    }
    assert_eq!(bus.control.dac.clut[0x10], [0x20, 0x21, 0x22]);
    assert_eq!(bus.control.dac.clut[0x11], [0x23, 0x24, 0x25]);
    // The address moved on after each blue.
    assert_eq!(dac_read(&mut bus, 0), 0x12);
    dac_write(&mut bus, 0, 0x11);
    let back: Vec<u8> = (0..3).map(|_| dac_read(&mut bus, 3)).collect();
    assert_eq!(back, [0x23, 0x24, 0x25]);
    // A colour takes effect with its blue: a new address drops a part one.
    dac_write(&mut bus, 0, 0x30);
    dac_write(&mut bus, 3, 0xFF);
    dac_write(&mut bus, 0, 0x31);
    assert_eq!(bus.control.dac.clut[0x30], [0; 3]);
    // The cursor's colours and the indirect registers.
    dac_write(&mut bus, 0, 2);
    for v in [1, 2, 3] {
        dac_write(&mut bus, 1, v);
    }
    assert_eq!(bus.control.dac.cursor_clut[2], [1, 2, 3]);
    dac_reg(&mut bus, dac::MISC_CTRL, 0x18);
    assert_eq!(dac_read(&mut bus, 2), 0x18);
    assert_eq!(bus.control.dac.depth(), Some(32));
    assert_eq!(bus.control.dac.clock_divider(), 2);
}

/// The sense lines with line `drive` (2 A, 1 B, 0 C) driven low, or none:
/// the protocol of Linux's controlfb.
fn sense(bus: &mut TntBus, drive: Option<u32>) -> u32 {
    let w = match drive {
        None => 0o77,
        Some(l) => 0o77 & !(1 << l | 1 << (l + 3)),
    };
    ctl_write(bus, reg::MON_SENSE, w);
    ctl_read(bus, reg::MON_SENSE) >> 6
}

#[test]
fn monitor_sense_reports_the_standard_and_extended_codes() {
    let mut bus = board(2);
    let extended = |bus: &mut TntBus| {
        // Two lines read with each line driven low in turn.
        let a = sense(bus, Some(2)) & 3;
        let b = sense(bus, Some(1));
        let c = sense(bus, Some(0)) >> 1;
        a << 4 | (b >> 2) << 3 | (b & 1) << 2 | c
    };
    for m in [Monitor::HIRES_13, Monitor::MULTISCAN_17, Monitor::NONE] {
        bus.control.set_monitor(m);
        assert_eq!(sense(&mut bus, None), u32::from(m.standard), "{m:?}");
        assert_eq!(extended(&mut bus), u32::from(m.extended), "{m:?}");
        // The driven line reads low.
        assert_eq!(sense(&mut bus, Some(2)) & 4, 0);
    }
}

#[test]
fn an_8_bit_picture_goes_through_the_colour_table() {
    let mut bus = board(2);
    program_640x480(&mut bus, 8, 0x280);
    let m = bus.control.mode().expect("a mode");
    assert_eq!((m.width, m.height, m.depth, m.pitch), (640, 480, 8, 0x280));
    assert_eq!(m.start, 0x200);
    dac_write(&mut bus, 0, 7);
    for v in [0x11, 0x22, 0x33] {
        dac_write(&mut bus, 3, v);
    }
    bus.write8(BE + 0x200, 7);
    bus.write8(BE + 0x200 + 0x280 * 2 + 5, 7);
    let mut px = Vec::new();
    assert_eq!(bus.control.render_xrgb(&mut px), Some((640, 480)));
    assert_eq!(px[0], 0x0011_2233);
    assert_eq!(px[1], 0);
    assert_eq!(px[2 * 640 + 5], 0x0011_2233);
}

#[test]
fn sixteen_and_thirty_two_bit_pictures_are_direct() {
    let mut bus = board(2);
    program_640x480(&mut bus, 16, 0x500);
    // Big-endian 1-5-5-5: full red, then full blue.
    bus.write16(BE + 0x200, 0x7C00);
    bus.write16(BE + 0x202, 0x001F);
    let mut px = Vec::new();
    bus.control.render_xrgb(&mut px).unwrap();
    assert_eq!(&px[..2], &[0x00FF_0000, 0x0000_00FF]);

    program_640x480(&mut bus, 32, 0xA20);
    assert_eq!(bus.control.mode().unwrap().start, 0x210);
    bus.write32(BE + 0x210, 0x0012_3456);
    bus.write32(BE + 0x210 + 0xA20, 0x00AB_CDEF);
    bus.control.render_xrgb(&mut px).unwrap();
    assert_eq!(px[0], 0x0012_3456);
    assert_eq!(px[640], 0x00AB_CDEF);
}

/// The hardware cursor System 7.5.3's driver turns on (RaDACal register
/// `0x20` bit 1): each line's part of it is in the 16 bytes before that
/// line's pixel 0, 4 bits a pixel (bit 3 drawn, bits 2-0 the cursor
/// colour), its left edge at the RaDACal's horizontal position. The
/// bytes are the arrow's top lines and the position as read from a state
/// the app saved with the pointer missing.
#[test]
fn the_hardware_cursor_is_drawn_from_the_bytes_before_each_line() {
    let mut bus = board(2);
    program_640x480(&mut bus, 32, 0xA20);
    // White, then black.
    dac_write(&mut bus, 0, 0);
    for v in [0xFF, 0xFF, 0xFF, 0, 0, 0] {
        dac_write(&mut bus, 1, v);
    }
    dac_reg(&mut bus, dac::CURSOR_POS_HI, 0x01);
    dac_reg(&mut bus, dac::CURSOR_POS_LO, 0x0D);
    // Lines 163-165 of the frame (the frame's start is `0x200`).
    for (y, line) in [
        (163, 0x8800_0000u32),
        (164, 0x8980_0000),
        (165, 0x8998_0000),
    ] {
        bus.write32(BE + 0x200 + y * 0xA20, line);
    }
    let grey = 0x0080_8080;
    for y in 160..170u32 {
        for x in 0..640u32 {
            bus.write32(BE + 0x210 + y * 0xA20 + 4 * x, grey);
        }
    }
    let mut px = Vec::new();
    // Off: the bytes are not shown.
    bus.control.render_xrgb(&mut px).unwrap();
    assert!(px[160 * 640..170 * 640].iter().all(|p| *p == grey));
    dac_reg(&mut bus, dac::MISC_CTRL, 0x1A);
    bus.control.render_xrgb(&mut px).unwrap();
    let at = |px: &[u32], x: usize, y: usize| px[y * 640 + x];
    let (w, b) = (0x00FF_FFFF, 0);
    assert_eq!(
        [
            at(&px, 268, 163),
            at(&px, 269, 163),
            at(&px, 270, 163),
            at(&px, 271, 163)
        ],
        [grey, w, w, grey]
    );
    assert_eq!(
        [at(&px, 269, 164), at(&px, 270, 164), at(&px, 271, 164)],
        [w, b, w]
    );
    assert_eq!(
        [
            at(&px, 269, 165),
            at(&px, 270, 165),
            at(&px, 271, 165),
            at(&px, 272, 165),
            at(&px, 273, 165)
        ],
        [w, b, b, w, grey]
    );
    assert_eq!(at(&px, 270, 162), grey);
    assert_eq!(at(&px, 270, 166), grey);
    // At the left edge a negative position cuts the cursor.
    dac_reg(&mut bus, dac::CURSOR_POS_HI, 0xFF);
    dac_reg(&mut bus, dac::CURSOR_POS_LO, 0xFF);
    bus.control.render_xrgb(&mut px).unwrap();
    assert_eq!([at(&px, 0, 164), at(&px, 1, 164)], [b, w]);
}

#[test]
fn the_start_address_and_pitch_place_the_picture() {
    let mut bus = board(2);
    program_640x480(&mut bus, 8, 0x300);
    ctl_write(&mut bus, reg::START_ADDR, 0x1_0000);
    dac_write(&mut bus, 0, 1);
    for v in [0xFF, 0, 0] {
        dac_write(&mut bus, 3, v);
    }
    bus.write8(BE + 0x1_0000 + 3 * 0x300 + 9, 1);
    let mut px = Vec::new();
    bus.control.render_xrgb(&mut px).unwrap();
    assert_eq!(px[3 * 640 + 9], 0x00FF_0000);
    assert_eq!(px.iter().filter(|p| **p != 0).count(), 1);
    // A pitch too short for the width is no mode.
    ctl_write(&mut bus, reg::PITCH, 0x200);
    assert_eq!(bus.control.mode(), None);
    // Stopping the timing generator turns the picture off.
    ctl_write(&mut bus, reg::PITCH, 0x300);
    ctl_write(&mut bus, reg::CTRL, 0x43B);
    assert_eq!(bus.control.render_xrgb(&mut px), None);
}

#[test]
fn the_little_endian_aperture_swaps_each_pixel() {
    let mut bus = board(2);
    program_640x480(&mut bus, 32, 0xA20);
    bus.write32(VRAM + 0x210, 0x4433_2211);
    assert_eq!(bus.read32(BE + 0x210), 0x1122_3344);
    program_640x480(&mut bus, 16, 0x500);
    bus.write16(VRAM + 0x210, 0x2211);
    assert_eq!(bus.read16(BE + 0x210), 0x1122);
    program_640x480(&mut bus, 8, 0x280);
    bus.write8(VRAM + 0x210, 0x5A);
    assert_eq!(bus.read8(BE + 0x210), 0x5A);
}

#[test]
fn the_wide_bus_mirrors_a_lone_bank_and_interleaves_two() {
    // The ROM's probe: 'Nano' at 0 on the wide bus, read back at 8.
    for (mb, mirrored) in [(2, true), (4, false)] {
        let mut bus = board(mb);
        ctl_write(&mut bus, reg::VRAM_ATTR, 0x50);
        bus.write32(BE, 0x4E61_6E6F);
        bus.write32(BE + 4, 0xFFFF_FFFF);
        assert_eq!(bus.read32(BE), 0x4E61_6E6F);
        assert_eq!(bus.read32(BE + 8) == 0x4E61_6E6F, mirrored, "{mb} MB");
    }
    // Two banks: eight bytes from each in turn.
    let mut bus = board(4);
    ctl_write(&mut bus, reg::VRAM_ATTR, 0x50);
    bus.write32(BE + 8, 0x0102_0304);
    assert_eq!(&bus.control.vram[BANK..BANK + 4], &[1, 2, 3, 4]);
    bus.write32(BE + 16, 0x0506_0708);
    assert_eq!(&bus.control.vram[8..12], &[5, 6, 7, 8]);
    // Off the wide bus the fourth 2 MB window is the optional bank, which
    // a 2 MB board does not have.
    ctl_write(&mut bus, reg::VRAM_ATTR, 0x11);
    bus.write8(BE + 0x60_0000, 9);
    assert_eq!(bus.control.vram[BANK], 9);
    let mut small = board(2);
    small.write8(BE + 0x60_0000, 9);
    assert_eq!(small.read8(BE + 0x60_0000), 0);
    assert_eq!(small.read8(BE + 0x40_0000), 0);
}

#[test]
fn the_vbl_interrupt_comes_each_frame_until_cleared() {
    let mut bus = board(2);
    program_640x480(&mut bus, 8, 0x280);
    gc32_write(&mut bus, 0x24, 1 << irq::CONTROL);
    // Not enabled in Control: no interrupt.
    bus.advance(REAL_MIPS * 1000 * 20);
    assert!(!bus.irq_pending());
    ctl_write(&mut bus, reg::INT_ENABLE, 0xC);
    let frame_instr = FRAME_CYCLES * REAL_MIPS / 7_834 * 1000 + 1000;
    for _ in 0..1000 {
        bus.advance(frame_instr / 1000);
        if bus.control.irq() {
            break;
        }
    }
    assert!(bus.control.irq(), "a VBL within a frame");
    assert!(bus.irq_pending());
    assert_eq!(ctl_read(&mut bus, reg::INT_STATUS), 4);
    // Cleared by taking bit 3 from 1 to 0.
    ctl_write(&mut bus, reg::INT_ENABLE, 0x4);
    assert_eq!(ctl_read(&mut bus, reg::INT_STATUS), 0);
    bus.advance(1);
    assert!(!bus.control.irq());
    gc32_write(&mut bus, 0x28, 1 << irq::CONTROL);
    assert!(!bus.irq_pending());
}

fn gc32_write(bus: &mut TntBus, off: u32, v: u32) {
    bus.write32(GC_BASE + off, le(v));
}

#[test]
fn a_saved_state_keeps_the_picture() {
    let rom = vec![0x60; ROM_SIZE];
    let mut m = Pm8500::with_vram(8, 4);
    m.load_rom(&rom);
    for (r, base) in [(0x14, REGS), (0x18, VRAM)] {
        m.bus.write32(CHAOS_BASE + 0x80_0000, le(1 << 11 | r));
        m.bus.write32(CHAOS_BASE + 0xC0_0000, le(base));
    }
    program_640x480(&mut m.bus, 8, 0x280);
    m.bus.control.set_monitor(Monitor::MULTISCAN_17);
    dac_write(&mut m.bus, 0, 9);
    for v in [1, 2, 3] {
        dac_write(&mut m.bus, 3, v);
    }
    m.bus.write8(BE + 0x200, 9);
    m.bus.write8(BE + 0x60_0000, 0x42);
    let mut before = Vec::new();
    m.render_xrgb(&mut before).unwrap();
    let state = m.save_state();

    let mut n = Pm8500::new(8);
    n.load_rom(&rom);
    n.load_state(&state).expect("loads");
    assert_eq!(n.bus.control.vram.len(), 2 * BANK);
    assert_eq!(n.bus.control.vram[BANK], 0x42);
    assert_eq!(n.bus.control.dac.clut[9], [1, 2, 3]);
    assert_eq!(n.bus.control.monitor, Monitor::MULTISCAN_17);
    assert_eq!(n.bus.control.regs, m.bus.control.regs);
    let mut after = Vec::new();
    assert_eq!(n.render_xrgb(&mut after), Some((640, 480)));
    assert_eq!(before, after);
    assert_eq!(after[0], 0x0001_0203);
}
