//! What the Mac OS ROM and the Mac OS itself needed beyond Open Firmware:
//! Heathrow's all-events acknowledge, the MESH cell, the SCC at its
//! Mac-compatible addresses, DBDMA as the ATA Manager drives it, and the
//! ATI chip's vertical-blank interrupt, DAC mask, direct-colour scanout
//! and hardware cursor.
use super::*;
use crate::dma::DMA_PULSE_CYCLES;
use ppc_core::Bus;

fn le_write(bus: &mut G3Bus, pa: u32, v: u32) {
    bus.write32(pa, v.swap_bytes());
}

fn le_read(bus: &mut G3Bus, pa: u32) -> u32 {
    bus.read32(pa).swap_bytes()
}

/// Instructions that advance the devices by about `cycles` device cycles.
fn advance_cycles(bus: &mut G3Bus, cycles: u32) {
    let instructions = u64::from(cycles) * u64::from(bus.mips) * 1000 / 7_834 + 1;
    bus.advance(instructions as u32);
}

/// The nanokernel acknowledges every latched event at once by writing
/// bit 31 to the clear register, then works from `level & enable`.
#[test]
fn writing_bit_31_to_the_clear_register_drops_every_event() {
    let mut bus = G3Bus::new(8);
    bus.set_irq(irq::VIA, true);
    bus.set_irq(irq::ATA1, true);
    le_write(
        &mut bus,
        HEATHROW_BASE + 0x24,
        1 << irq::VIA | 1 << irq::ATA1,
    );
    assert!(bus.irq_pending());
    le_write(&mut bus, HEATHROW_BASE + 0x28, 0x8000_0000);
    assert_eq!(le_read(&mut bus, HEATHROW_BASE + 0x20), 0);
    assert!(!bus.irq_pending(), "the lines are still high: no new edge");
    // The level register still shows the lines.
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x2C),
        1 << irq::VIA | 1 << irq::ATA1
    );
    // One bit acknowledges one event, as before.
    bus.set_irq(irq::VIA, false);
    bus.set_irq(irq::VIA, true);
    bus.set_irq(irq::SCC_A, true);
    le_write(&mut bus, HEATHROW_BASE + 0x28, 1 << irq::VIA);
    assert_eq!(le_read(&mut bus, HEATHROW_BASE + 0x20), 1 << irq::SCC_A);
    // The second bank has its own clear register.
    bus.set_irq(32 + 5, true);
    le_write(&mut bus, HEATHROW_BASE + 0x18, 0x8000_0000);
    assert_eq!(le_read(&mut bus, HEATHROW_BASE + 0x10), 0);
}

/// The SCSI Manager's bus scan: every selection on the empty MESH bus ends
/// in a time-out interrupt on Heathrow line 12.
#[test]
fn the_mesh_cell_times_out_selections_on_interrupt_12() {
    use crate::mesh::{seq, EXC_SEL_TIMEOUT, INT_CMD_DONE, INT_EXCEPTION, MESH_ID};
    let mut bus = G3Bus::new(8);
    let reg = |n: u32| HEATHROW_BASE + 0x1_0000 + (n << 4);
    bus.write8(reg(3), seq::RESET_MESH);
    assert_eq!(bus.read8(reg(14)), MESH_ID);
    bus.write8(reg(10), 0xFF);
    bus.write8(reg(9), 7);
    bus.write8(reg(11), 7);
    bus.write8(reg(12), 2);
    bus.write8(reg(3), seq::ARBITRATE);
    assert_eq!(bus.read8(reg(10)), INT_CMD_DONE);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x2C) & (1 << irq::MESH),
        1 << irq::MESH
    );
    bus.write8(reg(10), INT_CMD_DONE);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x2C) & (1 << irq::MESH),
        0
    );
    bus.write8(reg(3), seq::SELECT);
    advance_cycles(&mut bus, 100);
    assert_eq!(bus.read8(reg(10)), 0, "still selecting");
    advance_cycles(&mut bus, 30_000);
    assert_eq!(bus.read8(reg(10)), INT_EXCEPTION);
    assert_eq!(bus.read8(reg(7)), EXC_SEL_TIMEOUT);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x20) & (1 << irq::MESH),
        1 << irq::MESH
    );
    assert_eq!(bus.mesh.timeouts[2], 1);
    bus.write8(reg(10), 0xFF);

    // With a disk at ID 2 the selection succeeds and the bus is busy.
    bus.attach_scsi_disk(2, vec![0x5A; 16 * 512]);
    bus.write8(reg(3), seq::ARBITRATE);
    bus.write8(reg(10), 0xFF);
    bus.write8(reg(3), seq::SELECT);
    advance_cycles(&mut bus, 1000);
    assert_eq!(bus.read8(reg(10)), INT_CMD_DONE);
    assert_eq!(bus.read8(reg(5)) & 0x40, 0x40, "BSY");
    assert_eq!(bus.read8(reg(4)), 0x20 | 2, "REQ, command phase");
    assert!(bus.mesh.connected());
}

/// The Mac OS serial driver uses the SCC at `+0x12000` (B control, A
/// control, B data, A data, two bytes apart); Open Firmware uses the
/// `escc` addresses. Both reach the same chip.
#[test]
fn the_scc_answers_at_its_mac_compatible_addresses() {
    let mut bus = G3Bus::new(8);
    let legacy = HEATHROW_BASE + 0x1_2000;
    let escc = HEATHROW_BASE + 0x1_3000;
    bus.write8(legacy + 6, b'A'); // channel A data
    bus.write8(escc + 0x30, b'B'); // the same register
    assert_eq!(bus.console, b"AB");
    // Write register 12 of channel A (the time constant) through the
    // legacy control address and read it back through the other one.
    bus.write8(legacy + 2, 12);
    bus.write8(legacy + 2, 0x5A);
    bus.write8(escc + 0x20, 12);
    assert_eq!(bus.read8(escc + 0x20), 0x5A);
    // Channel B data does not reach the console.
    bus.write8(legacy + 4, b'x');
    assert_eq!(bus.console, b"AB");
}

fn desc(bus: &mut G3Bus, at: u32, command: u16, req: u16, address: u32) {
    bus.write32(at, (u32::from(req) | u32::from(command) << 16).swap_bytes());
    bus.write32(at + 4, address.swap_bytes());
    bus.write32(at + 8, 0);
    bus.write32(at + 12, 0);
}

/// Let the drives finish what they were given: a command takes half a
/// millisecond before data moves and the interrupt is out.
fn drive_done(bus: &mut G3Bus) {
    for _ in 0..2000 {
        if bus.ata_busy == [0, 0] {
            return;
        }
        let n = 8 * u64::from(bus.mips) * 1000 / 7_834 + 1;
        bus.advance(n as u32);
    }
    panic!("the drive never finished");
}

fn packet_dma(bus: &mut G3Bus, p: [u8; 12]) {
    let reg = |n: u32| HEATHROW_BASE + ATA_BASE[1] + (n << 4);
    bus.write8(reg(6), 0xA0);
    bus.write8(reg(1), 1); // DMA
    bus.write8(reg(4), 0x00);
    bus.write8(reg(5), 0xF8);
    bus.write8(reg(7), 0xA0);
    for pair in p.chunks(2) {
        bus.write16(reg(0), u16::from(pair[0]) << 8 | u16::from(pair[1]));
    }
}

/// The Mac OS ATA Manager's way with DBDMA (found with a Mac OS 8.5 CD):
/// INPUT_MORE descriptors, a NOP that interrupts, a STOP; the interrupt
/// is a pulse with a width, visible in Heathrow's level register (the
/// manager polls it and reports error -9336 when it never sees it); and a
/// transfer longer than one descriptor list continues with a new command
/// pointer and WAKE while RUN is still set.
#[test]
fn the_ata_manager_s_dbdma_sequence_reads_a_disc() {
    use crate::dbdma::{cmd, reg, status};
    let mut bus = G3Bus::new(16);
    let image: Vec<u8> = (0..64 * 2048)
        .map(|i| (i / 2048 * 7 + i % 251) as u8)
        .collect();
    bus.attach_cdrom(1, 0, Some(image.clone()));
    let dma = |r: u32| HEATHROW_BASE + ATA_DMA_BASE[1] + r;
    let line = |bus: &mut G3Bus| le_read(bus, HEATHROW_BASE + 0x2C) & (1 << irq::ATA1_DMA) != 0;
    let int_always = 3 << 4;
    // The first read answers UNIT ATTENTION; clear it with a TEST UNIT READY.
    let reg7 = HEATHROW_BASE + ATA_BASE[1] + 0x70;
    bus.write8(HEATHROW_BASE + ATA_BASE[1] + 0x60, 0xA0);
    bus.write8(HEATHROW_BASE + ATA_BASE[1] + 0x10, 0);
    bus.write8(reg7, 0xA0);
    for _ in 0..6 {
        bus.write16(HEATHROW_BASE + ATA_BASE[1], 0);
    }
    drive_done(&mut bus);
    bus.read8(reg7);

    // 4 blocks (8192 bytes) from block 10, in two descriptor lists of 4096.
    desc(&mut bus, 0x1000, cmd::INPUT_MORE << 12, 4096, 0x8000);
    desc(&mut bus, 0x1010, (cmd::NOP << 12) | int_always, 0, 0);
    desc(&mut bus, 0x1020, cmd::STOP << 12, 0, 0);
    le_write(&mut bus, dma(reg::CONTROL), status::RUN << 16);
    le_write(&mut bus, dma(reg::COMMAND_PTR_LO), 0x1000);
    le_write(
        &mut bus,
        dma(reg::CONTROL),
        ((status::RUN | status::WAKE) << 16) | status::RUN | status::WAKE,
    );
    assert!(!line(&mut bus));
    packet_dma(&mut bus, [0xA8, 0, 0, 0, 0, 10, 0, 0, 0, 4, 0, 0]);
    assert!(!line(&mut bus), "the drive is still reading");
    drive_done(&mut bus);
    assert_eq!(bus.ram[0x8000..0x9000], image[10 * 2048..12 * 2048]);
    assert!(
        line(&mut bus),
        "the NOP's interrupt is on the level register"
    );
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x20) & (1 << irq::ATA1_DMA),
        1 << irq::ATA1_DMA,
        "and latched as an event"
    );
    // It is a pulse: about 130 microseconds later the line is low again.
    advance_cycles(&mut bus, 600);
    assert!(line(&mut bus));
    advance_cycles(&mut bus, 600);
    assert!(!line(&mut bus));
    // The channel sits on the STOP with RUN set and takes a new pointer.
    assert_eq!(le_read(&mut bus, dma(reg::STATUS)) & 0xFF00, status::RUN);
    assert_eq!(le_read(&mut bus, dma(reg::COMMAND_PTR_LO)), 0x1020);
    desc(&mut bus, 0x1000, cmd::INPUT_MORE << 12, 4096, 0x9000);
    desc(&mut bus, 0x1010, (cmd::NOP << 12) | int_always, 0, 0);
    desc(&mut bus, 0x1020, cmd::STOP << 12, 0, 0);
    le_write(&mut bus, dma(reg::COMMAND_PTR_LO), 0x1000);
    assert_eq!(le_read(&mut bus, dma(reg::COMMAND_PTR_LO)), 0x1000);
    le_write(
        &mut bus,
        dma(reg::CONTROL),
        ((status::RUN | status::WAKE) << 16) | status::RUN | status::WAKE,
    );
    assert_eq!(bus.ram[0x9000..0xA000], image[12 * 2048..14 * 2048]);
    assert!(line(&mut bus));
    assert_eq!(bus.read8(reg7) & 0x89, 0, "the command is complete");
    // Stopping the channel takes the line away at once.
    le_write(&mut bus, dma(reg::CONTROL), status::RUN << 16);
    assert!(!line(&mut bus));
    // A running channel does not take a new pointer.
    desc(&mut bus, 0x1100, cmd::INPUT_MORE << 12, 2048, 0xA000);
    desc(&mut bus, 0x1110, cmd::STOP << 12, 0, 0);
    le_write(&mut bus, dma(reg::COMMAND_PTR_LO), 0x1100);
    le_write(
        &mut bus,
        dma(reg::CONTROL),
        (status::RUN << 16) | status::RUN,
    );
    assert_eq!(
        le_read(&mut bus, dma(reg::STATUS)) & 0xFF00,
        status::RUN | status::ACTIVE,
        "waiting for the drive"
    );
    le_write(&mut bus, dma(reg::COMMAND_PTR_LO), 0x2000);
    assert_eq!(le_read(&mut bus, dma(reg::COMMAND_PTR_LO)), 0x1100);
}

/// A CD read that fills the ATA Manager's program (eight transfers), as Mac
/// OS 8.5's Installer makes them. The channel's interrupt comes first; its
/// acknowledge in Heathrow's clear register takes the level down, so that
/// the driver's handler runs; the handler answers with an empty follow-up
/// program, which interrupts too; and only then does the drive say it is
/// done. When the drive's interrupt came with the data, the driver failed
/// the read and the Installer stopped with "Problems were encountered
/// reading the source file".
#[test]
fn a_full_dma_program_is_followed_up_before_the_drive_is_done() {
    // The last data moves when the drive is ready, or inside the driver's
    // own start of a second full program.
    full_dma_programs(1);
    full_dma_programs(2);
}

fn full_dma_programs(programs: u32) {
    use crate::dbdma::{cmd, reg, status};
    let mut bus = G3Bus::new(16);
    let image: Vec<u8> = (0..64 * 2048)
        .map(|i| (i / 2048 * 7 + i % 251) as u8)
        .collect();
    bus.attach_cdrom(1, 0, Some(image.clone()));
    let dma = |r: u32| HEATHROW_BASE + ATA_DMA_BASE[1] + r;
    let status_reg = HEATHROW_BASE + ATA_BASE[1] + 0x70;
    let (channel, drive) = (1 << irq::ATA1_DMA, 1 << irq::ATA1);
    let level = |bus: &mut G3Bus| le_read(bus, HEATHROW_BASE + 0x2C) & (channel | drive);
    let acknowledge = |bus: &mut G3Bus| {
        le_write(bus, HEATHROW_BASE + 0x28, 0x8000_0000);
        le_write(bus, HEATHROW_BASE + 0x28, channel);
    };
    let go = |bus: &mut G3Bus| {
        le_write(bus, dma(reg::COMMAND_PTR_LO), 0x1000);
        let run = status::RUN | status::WAKE;
        le_write(bus, dma(reg::CONTROL), run << 16 | run);
    };
    // `transfers` blocks to `at`, the NOP that interrupts, the STOP.
    let program = |bus: &mut G3Bus, transfers: u32, at: u32| {
        for i in 0..transfers {
            desc(
                bus,
                0x1000 + 16 * i,
                cmd::INPUT_MORE << 12,
                2048,
                at + 2048 * i,
            );
        }
        let end = 0x1000 + 16 * transfers;
        desc(bus, end, (cmd::NOP << 12) | 3 << 4, 0, 0);
        desc(bus, end + 16, cmd::STOP << 12, 0, 0);
    };
    // Time passes in the machine's small steps.
    let pass = |bus: &mut G3Bus, cycles: u32| {
        for _ in 0..cycles / 8 {
            advance_cycles(bus, 8);
        }
    };
    // The first packet answers UNIT ATTENTION: a TEST UNIT READY.
    packet_dma(&mut bus, [0; 12]);
    drive_done(&mut bus);
    bus.read8(status_reg);

    program(&mut bus, 8, 0x8000);
    go(&mut bus);
    let blocks = 8 * programs;
    packet_dma(
        &mut bus,
        [0xA8, 0, 0, 0, 0, 10, 0, 0, 0, blocks as u8, 0, 0],
    );
    pass(&mut bus, ATA_COMMAND_CYCLES + 200);
    assert_eq!(level(&mut bus), channel, "the channel's interrupt alone");
    for n in 1..programs {
        acknowledge(&mut bus);
        assert_eq!(level(&mut bus), 0);
        program(&mut bus, 8, 0x8000 + n * 8 * 2048);
        go(&mut bus);
        assert_eq!(level(&mut bus), channel, "still not the drive's");
    }
    let end = 0x8000 + blocks as usize * 2048;
    assert_eq!(
        bus.ram[0x8000..end],
        image[10 * 2048..(10 + blocks as usize) * 2048]
    );
    acknowledge(&mut bus);
    assert_eq!(level(&mut bus), 0, "acknowledged: the line is down");
    // The follow-up program with nothing left to move ends at once.
    program(&mut bus, 0, 0);
    go(&mut bus);
    assert_eq!(level(&mut bus), channel, "its interrupt, the drive busy");
    acknowledge(&mut bus);
    pass(&mut bus, ATA_STATUS_CYCLES - 400);
    assert_eq!(level(&mut bus), 0, "the drive takes its time");
    pass(&mut bus, 600);
    assert_eq!(level(&mut bus), drive, "and is done");
    assert_eq!(bus.read8(status_reg) & 0x89, 0);
    assert_eq!(level(&mut bus), 0);
}

fn ati_reg(n: usize) -> ati::Target {
    ati::Target::Reg(0x400 + n)
}

fn ati_w32(a: &mut ati::AtiRage, n: usize, v: u32) {
    for (k, byte) in v.to_le_bytes().iter().enumerate() {
        a.write(ati_reg(n + k), *byte);
    }
}

/// A mode of `w` x `h` at CRTC depth code `code`, the frame at VRAM
/// offset 0x400.
fn ati_mode(a: &mut ati::AtiRage, w: u32, h: u32, code: u32) {
    ati_w32(a, ati::reg::CRTC_H_TOTAL_DISP, (w / 8 - 1) << 16);
    ati_w32(a, ati::reg::CRTC_V_TOTAL_DISP, (h - 1) << 16);
    ati_w32(a, ati::reg::CRTC_GEN_CNTL, 0x0200_0000 | code << 8);
    ati_w32(a, ati::reg::CRTC_OFF_PITCH, ((w / 8) << 22) | (0x400 / 8));
}

/// The vertical-blank interrupt: 60 times a second, enabled by bit 1 of
/// `CRTC_INT_CNTL`, acknowledged by writing a one to bit 2, delivered on
/// Heathrow line 22.
#[test]
fn the_ati_vertical_blank_interrupts_at_60_hz_on_line_22() {
    let mut m = BeigeG3::new(8);
    let int = ati_reg(ati::reg::CRTC_INT_CNTL);
    let line = |bus: &mut G3Bus| le_read(bus, HEATHROW_BASE + 0x2C) & (1 << irq::VIDEO) != 0;
    // Not enabled: the flag goes up, the line stays down.
    advance_cycles(&mut m.bus, FRAME_CYCLES + 10);
    assert_eq!(m.bus.frames, 1);
    let a = m.bus.ati.as_mut().unwrap();
    assert_eq!(a.vblanks, 1);
    assert_eq!(a.read(int) & ati::VBLANK_INT, ati::VBLANK_INT);
    assert!(!a.irq());
    assert!(!line(&mut m.bus));
    // Acknowledge and enable: the next blank raises the line.
    let a = m.bus.ati.as_mut().unwrap();
    a.write(int, ati::VBLANK_INT_EN | ati::VBLANK_INT);
    assert_eq!(
        a.read(int) & (ati::VBLANK_INT_EN | ati::VBLANK_INT),
        ati::VBLANK_INT_EN
    );
    advance_cycles(&mut m.bus, FRAME_CYCLES);
    assert!(m.bus.ati.as_ref().unwrap().irq());
    assert!(line(&mut m.bus));
    // Writing the enable alone keeps the pending interrupt; a one clears it.
    let a = m.bus.ati.as_mut().unwrap();
    a.write(int, ati::VBLANK_INT_EN);
    assert!(a.irq());
    a.write(int, ati::VBLANK_INT_EN | ati::VBLANK_INT);
    assert!(!a.irq());
    m.bus.advance(1);
    assert!(!line(&mut m.bus));
    // A second of device time is sixty frames.
    let before = m.bus.frames;
    advance_cycles(&mut m.bus, FRAME_CYCLES * 60);
    assert_eq!(m.bus.frames - before, 60);
    // Without a video chip nothing interrupts.
    m.bus.ati = None;
    advance_cycles(&mut m.bus, FRAME_CYCLES * 2);
    assert!(!line(&mut m.bus));
}

/// `step_frame` runs to the next vertical blank; the instruction rate is
/// what a frontend sets it to.
#[test]
fn a_frame_is_a_sixtieth_of_the_configured_instruction_rate() {
    let mut m = BeigeG3::new(8);
    assert!(m.load_rom(&vec![0x60; ROM_SIZE])); // ori r0,r0,0x6060 everywhere
    m.bus.mips = 6;
    let frames = m.bus.frames;
    m.step_frame();
    assert_eq!(m.bus.frames, frames + 1);
    // 6 MIPS: 100,000 instructions a frame; the time base counts them.
    let t0 = m.cpu.tb;
    m.step_frame();
    let ran = (m.cpu.tb - t0) * u64::from(m.cpu.tb_div);
    assert!((90_000..=110_000).contains(&ran), "{ran}");
}

/// 8-bit pixels go through the palette and the DAC mask; 16-bit pixels
/// are big-endian 1-5-5-5 and 32-bit ones xRGB, as the Mac OS draws them.
#[test]
fn the_ati_scanout_decodes_8_16_and_32_bits() {
    let mut a = ati::AtiRage::new(4);
    let mut out = Vec::new();
    assert_eq!(a.render_xrgb(&mut out), None, "no mode yet");
    ati_mode(&mut a, 640, 480, 2);
    a.write(ati_reg(ati::reg::DAC_REGS), 0x81);
    for v in [0x10, 0x20, 0x30] {
        a.write(ati_reg(ati::reg::DAC_REGS + 1), v);
    }
    a.write(ati_reg(ati::reg::DAC_REGS), 0x01);
    for v in [0xAA, 0xBB, 0xCC] {
        a.write(ati_reg(ati::reg::DAC_REGS + 1), v);
    }
    a.write(ati::Target::Vram(0x400 + 3), 0x81);
    assert_eq!(a.render_xrgb(&mut out), Some((640, 480)));
    assert_eq!(out.len(), 640 * 480);
    assert_eq!(out[3], 0x10_2030);
    let (w, h, bpp, bytes, stride) = a.scanout().expect("a frame");
    assert_eq!((w, h, bpp, stride, bytes[3]), (640, 480, 8, 640, 0x81));
    // The DAC mask removes index bits.
    assert_eq!(a.dac_mask(), 0xFF);
    a.write(ati_reg(ati::reg::DAC_REGS + 2), 0x7F);
    a.render_xrgb(&mut out);
    assert_eq!(out[3], 0xAA_BBCC);
    // 800x600 at 16 bits: 0x7C1F is red 31, green 0, blue 31.
    ati_mode(&mut a, 800, 600, 4);
    assert_eq!(a.mode(), Some((800, 600, 16, 0x400, 1600)));
    a.write(ati::Target::Vram(0x400 + 1600 + 4), 0x7C);
    a.write(ati::Target::Vram(0x400 + 1600 + 5), 0x1F);
    let capacity = {
        a.render_xrgb(&mut out);
        out.capacity()
    };
    assert_eq!(out.len(), 800 * 600);
    assert_eq!(out[800 + 2], 0xFF_00FF);
    // The buffer is reused: a second frame does not allocate.
    a.render_xrgb(&mut out);
    assert_eq!(out.capacity(), capacity);
    // 1024x768 at 32 bits (3 MB of the 4): x, R, G, B.
    ati_mode(&mut a, 1024, 768, 6);
    assert_eq!(a.mode(), Some((1024, 768, 32, 0x400, 4096)));
    for (k, v) in [0x00, 0x12, 0x34, 0x56].iter().enumerate() {
        a.write(ati::Target::Vram(0x400 + 4096 * 767 + 4 * 1023 + k), *v);
    }
    assert_eq!(a.render_xrgb(&mut out), Some((1024, 768)));
    assert_eq!(out[1024 * 768 - 1], 0x12_3456);
    // A frame that does not fit the video RAM has no scanout slice and
    // draws its missing lines black.
    let mut small = ati::AtiRage::new(1);
    ati_mode(&mut small, 1024, 768, 6);
    assert!(small.scanout().is_none());
    assert_eq!(small.render_xrgb(&mut out), Some((1024, 768)));
    assert_eq!(out[1024 * 768 - 1], 0);
}

/// The hardware cursor the Mac OS driver uses: 64x64 two-bit pixels at
/// `CUR_OFFSET` * 8, drawn over the picture when `GEN_TEST_CNTL` bit 7 is set.
#[test]
fn the_ati_hardware_cursor_is_drawn_over_the_picture() {
    let mut a = ati::AtiRage::new(2);
    ati_mode(&mut a, 640, 480, 2);
    // Palette entry 0 is mid grey: the whole picture.
    a.write(ati_reg(ati::reg::DAC_REGS), 0);
    for v in [0x80, 0x80, 0x80] {
        a.write(ati_reg(ati::reg::DAC_REGS + 1), v);
    }
    // The image at VRAM offset 1 MB (behind the frame): transparent
    // everywhere, then in row 0 the pixels colour 0, colour 1,
    // transparent, complement.
    let image = 0x10_0000;
    for i in 0..1024 {
        a.write(ati::Target::Vram(image + i), 0xAA);
    }
    a.write(ati::Target::Vram(image), 0b11_10_01_00);
    ati_w32(&mut a, ati::reg::CUR_OFFSET, (image / 8) as u32);
    ati_w32(&mut a, ati::reg::CUR_CLR0, 0xFFFF_FF00);
    ati_w32(&mut a, ati::reg::CUR_CLR1, 0x0000_0000);
    ati_w32(&mut a, ati::reg::CUR_HORZ_VERT_POSN, 20 << 16 | 100);
    let mut out = Vec::new();
    a.render_xrgb(&mut out);
    assert!(out.iter().all(|p| *p == 0x80_8080), "the cursor is off");
    ati_w32(&mut a, ati::reg::GEN_TEST_CNTL, 0x80);
    a.render_xrgb(&mut out);
    let row = &out[20 * 640 + 100..20 * 640 + 104];
    assert_eq!(row, [0xFF_FFFF, 0x00_0000, 0x80_8080, 0x7F_7F7F]);
    assert_eq!(
        out[21 * 640 + 100],
        0x80_8080,
        "the next row is transparent"
    );
    // Skipped columns: with a horizontal offset of 1 the image starts at
    // its second pixel.
    ati_w32(&mut a, ati::reg::CUR_HORZ_VERT_OFF, 1);
    a.render_xrgb(&mut out);
    assert_eq!(out[20 * 640 + 100], 0x00_0000);
    // Above the top edge: the driver moves CUR_OFFSET past the hidden rows
    // and sets the vertical offset to their number; the image is that
    // much shorter and nothing below it is drawn.
    ati_w32(&mut a, ati::reg::CUR_HORZ_VERT_POSN, 100);
    ati_w32(&mut a, ati::reg::CUR_HORZ_VERT_OFF, 60 << 16);
    let offset = a.reg32(ati::reg::CUR_OFFSET);
    ati_w32(&mut a, ati::reg::CUR_OFFSET, offset + 60 * 2);
    for b in 0..64 * 16 {
        // Rows after the image (a picture of colour 1) must not be shown.
        a.write(ati::Target::Vram((offset as usize + 64 * 2) * 8 + b), 0x55);
    }
    a.render_xrgb(&mut out);
    assert_eq!(
        out[2 * 640 + 101],
        0x80_8080,
        "the image's last rows, not what follows it"
    );
    ati_w32(&mut a, ati::reg::CUR_OFFSET, offset);
    // At the right edge the cursor is clipped, not wrapped.
    ati_w32(&mut a, ati::reg::CUR_HORZ_VERT_OFF, 0);
    ati_w32(&mut a, ati::reg::CUR_HORZ_VERT_POSN, 20 << 16 | 639);
    a.render_xrgb(&mut out);
    assert_eq!(out[20 * 640 + 639], 0xFF_FFFF);
    assert_eq!(out[21 * 640], 0x80_8080);
    // `frame` is the same picture.
    assert_eq!(a.frame().unwrap().pixels, out);
}

/// The frontends' input calls reach the ADB devices behind Cuda.
#[test]
fn keys_and_the_mouse_reach_the_adb_devices() {
    let mut m = BeigeG3::new(8);
    assert_eq!(m.bus.cuda.adb.pending_input_address(), None);
    m.mouse_move(5, -3);
    assert_eq!(m.bus.cuda.adb.pending_input_address(), Some(3));
    let mut m = BeigeG3::new(8);
    m.key_event(0x00, true);
    assert_eq!(m.bus.cuda.adb.pending_input_address(), Some(2));
    let mut m = BeigeG3::new(8);
    m.mouse_button(true);
    assert_eq!(m.bus.cuda.adb.pending_input_address(), Some(3));
}

/// A saved state brings back the processor, RAM, the devices and the hard
/// disk; the ROM is checked, not stored, and a CD stays in its drive.
#[test]
fn a_saved_state_restores_the_machine_and_keeps_the_disc() {
    let mut m = BeigeG3::new(8);
    assert!(m.load_rom(&vec![0x60; ROM_SIZE]));
    m.bus.attach_disk(0, 0, vec![0x11; 16 * 512]);
    m.bus.attach_cdrom(1, 0, Some(vec![0x22; 4 * 2048]));
    m.run(5000);
    m.bus.ram[0x1234] = 0x77;
    m.bus.nvram[5] = 9;
    m.bus.cuda.pram[3] = 4;
    m.bus.mips = 100;
    let ati = m.bus.ati.as_mut().unwrap();
    ati.palette[200] = [1, 2, 3];
    ati.write(ati::Target::Vram(0x5000), 0xAB);
    ati_mode(ati, 640, 480, 2);
    let state = m.save_state();
    assert!(state.len() > 8 << 20, "RAM is in it");
    assert!(state.len() < 12 << 20, "the CD image and the ROM are not");
    let (pc, tb, frames) = (m.cpu.pc, m.cpu.tb, m.bus.frames);

    // Change everything, then go back.
    m.run(70_000);
    m.bus.ram[0x1234] = 0;
    m.bus.nvram[5] = 0;
    m.bus.cuda.pram[3] = 0;
    m.bus.ata[0].drives[0]
        .as_mut()
        .unwrap()
        .image
        .as_mut()
        .unwrap()[100] = 0x99;
    m.bus.ati.as_mut().unwrap().palette[200] = [0; 3];
    m.cpu.gpr[7] = 0xDEAD_BEEF;
    assert_ne!(m.cpu.pc, pc);
    m.load_state(&state).expect("loads");
    assert_eq!((m.cpu.pc, m.cpu.tb, m.bus.frames), (pc, tb, frames));
    assert_eq!(m.cpu.gpr[7], 0);
    assert_eq!(
        (m.bus.ram[0x1234], m.bus.nvram[5], m.bus.cuda.pram[3]),
        (0x77, 9, 4)
    );
    assert_eq!(m.bus.mips, 100);
    let ati = m.bus.ati.as_ref().unwrap();
    assert_eq!(ati.palette[200], [1, 2, 3]);
    assert_eq!(ati.vram[0x5000], 0xAB);
    assert_eq!(ati.mode(), Some((640, 480, 8, 0x400, 640)));
    let disk = m.bus.ata[0].drives[0].as_ref().unwrap();
    assert_eq!(
        disk.image.as_ref().unwrap()[100],
        0x11,
        "the disk as it was"
    );
    let cd = m.bus.ata[1].drives[0].as_ref().unwrap();
    assert_eq!(
        cd.image.as_ref().map(Vec::len),
        Some(4 * 2048),
        "the disc stays"
    );
    assert_eq!(m.bus.rom.len(), ROM_SIZE, "the ROM stays");
    // The restored machine is the saved one: it saves to the same bytes
    // and runs on the same way.
    assert_eq!(m.save_state(), state);
    m.run(1000);
    let after = m.cpu.pc;
    m.load_state(&state).unwrap();
    m.run(1000);
    assert_eq!(m.cpu.pc, after);

    // Refusals: another ROM, a foreign file, a cut-off state.
    let mut other = BeigeG3::new(8);
    assert!(other.load_rom(&vec![0x61; ROM_SIZE]));
    assert!(other
        .load_state(&state)
        .unwrap_err()
        .contains("different ROM"));
    assert!(m.load_state(b"QD700SV2....").is_err());
    assert!(m.load_state(&state[..state.len() / 2]).is_err());
    assert!(m.load_state(&state[..10]).is_err());
}

/// The monitor sense lines on `GP_IO` (A = pin 13, B = pin 12, C = pin 8),
/// read the way the Mac OS and Linux drivers do it: undriven for the sense
/// code, then with each line driven low for the extended code.
#[test]
fn the_monitor_sense_lines_give_apple_s_sense_codes() {
    fn sense(a: &mut ati::AtiRage) -> u32 {
        let gp = ati::reg::GP_IO;
        let rd = |a: &mut ati::AtiRage| {
            u32::from(a.read(ati_reg(gp))) | u32::from(a.read(ati_reg(gp + 1))) << 8
        };
        ati_w32(a, gp, 0);
        let i = rd(a);
        let mut s = ((i & 0x3000) >> 3) | (i & 0x100);
        ati_w32(a, gp, 0x2000_0000); // A low
        let i = rd(a);
        s |= ((i & 0x1000) >> 7) | ((i & 0x100) >> 4);
        ati_w32(a, gp, 0x1000_0000); // B low
        let i = rd(a);
        s |= ((i & 0x2000) >> 10) | ((i & 0x100) >> 6);
        ati_w32(a, gp, 0x0100_0000); // C low
        s |= (rd(a) & 0x3000) >> 12;
        ati_w32(a, gp, 0);
        s
    }
    let mut a = ati::AtiRage::new(2);
    assert_eq!(a.monitor, ati::Monitor::MULTISCAN_21, "the default monitor");
    assert_eq!(sense(&mut a), 0x623);
    for (monitor, code) in [
        (ati::Monitor::NONE, 0x73F),
        (ati::Monitor::MULTISCAN_17, 0x60B),
        (ati::Monitor::MULTISCAN_14, 0x603),
        (ati::Monitor::VGA, 0x717),
        (ati::Monitor::RGB_21, 0x000),
    ] {
        a.monitor = monitor;
        assert_eq!(sense(&mut a), code, "{monitor:?}");
    }
    // A line driven high reads high whatever the monitor does, and pins
    // that are not sense lines read what is driven on them.
    a.monitor = ati::Monitor::RGB_21;
    ati_w32(&mut a, ati::reg::GP_IO, 0x2001_2001);
    assert_eq!(a.read(ati_reg(ati::reg::GP_IO + 1)), 0x20);
    assert_eq!(a.read(ati_reg(ati::reg::GP_IO)), 0x01);
    // The direction bits read back.
    assert_eq!(a.read(ati_reg(ati::reg::GP_IO + 3)), 0x20);
}

/// The Mach64 drawing engine through the chip's registers: a fill and an
/// overlapping copy land in the frame the CRTC shows, the split coordinate
/// registers are views of the combined ones, and the status registers
/// read idle.
#[test]
fn the_ati_drawing_engine_fills_and_copies_in_the_displayed_frame() {
    use crate::ati2d::{reg as e, MIX_S, SRC_BLIT, SRC_FRGD_CLR};
    let mut a = ati::AtiRage::new(2);
    ati_mode(&mut a, 640, 480, 2);
    for (i, c) in [(1u8, [0xFF, 0, 0]), (2, [0, 0xFF, 0])] {
        a.write(ati_reg(ati::reg::DAC_REGS), i);
        for v in c {
            a.write(ati_reg(ati::reg::DAC_REGS + 1), v);
        }
    }
    // The engine's destination is the displayed surface: offset 0x400,
    // pitch 640.
    let off_pitch = ((640 / 8) << 22) | (0x400 / 8);
    ati_w32(&mut a, e::DST_OFF_PITCH, off_pitch);
    ati_w32(&mut a, e::SRC_OFF_PITCH, off_pitch);
    ati_w32(&mut a, e::SC_LEFT_RIGHT, 639 << 16);
    ati_w32(&mut a, e::SC_TOP_BOTTOM, 479 << 16);
    ati_w32(&mut a, e::DP_PIX_WIDTH, 0x0002_0202);
    ati_w32(&mut a, e::DP_WRITE_MASK, 0xFFFF_FFFF);
    ati_w32(&mut a, e::DP_MIX, MIX_S << 16 | 3);
    ati_w32(&mut a, e::DP_SRC, SRC_FRGD_CLR << 8);
    ati_w32(&mut a, e::DP_FRGD_CLR, 1);
    ati_w32(&mut a, e::DST_CNTL, 3);
    // A red 100x50 rectangle at (20, 10), set through the split registers.
    ati_w32(&mut a, e::DST_X, 20);
    ati_w32(&mut a, e::DST_Y, 10);
    assert_eq!(a.reg32(e::DST_Y_X), 20 << 16 | 10);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 100 << 16 | 50);
    assert_eq!((a.engine_draws, a.engine_pixels), (1, 5000));
    assert_eq!(
        a.reg32(e::DST_Y_X) & 0xFFFF,
        60,
        "the destination moved down"
    );
    let mut px = Vec::new();
    a.render_xrgb(&mut px);
    let at = |px: &[u32], x: usize, y: usize| px[y * 640 + x];
    assert_eq!(at(&px, 20, 10), 0xFF_0000);
    assert_eq!(at(&px, 119, 59), 0xFF_0000);
    assert_eq!(
        (at(&px, 19, 10), at(&px, 120, 59), at(&px, 20, 60)),
        (0, 0, 0)
    );
    // Direct video RAM writes and the engine see the same memory.
    a.write(ati::Target::Vram(0x400 + 10 * 640 + 25), 2);
    // Copy the rectangle 30 pixels right and 20 down (overlapping).
    ati_w32(&mut a, e::DP_SRC, SRC_BLIT << 8);
    ati_w32(&mut a, e::SRC_Y_X, 20 << 16 | 10);
    ati_w32(&mut a, e::DST_Y_X, 50 << 16 | 30);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 100 << 16 | 50);
    a.render_xrgb(&mut px);
    assert_eq!(at(&px, 55, 30), 0x00_FF00, "the green pixel came along");
    assert_eq!(at(&px, 149, 79), 0xFF_0000);
    assert_eq!(at(&px, 20, 10), 0xFF_0000, "the source part outside stays");
    assert_eq!(at(&px, 150, 79), 0);
    assert_eq!(a.engine_draws, 2);
    // Idle, with an empty FIFO; the status registers are read-only.
    ati_w32(&mut a, e::GUI_STAT, 0xFFFF_FFFF);
    ati_w32(&mut a, e::FIFO_STAT, 0xFFFF_FFFF);
    assert_eq!((a.reg32(e::GUI_STAT), a.reg32(e::FIFO_STAT)), (0, 0));
}

/// A descriptor with a `cmdDep` field.
fn desc_dep(bus: &mut G3Bus, at: u32, command: u16, req: u16, address: u32, dep: u32) {
    desc(bus, at, command, req, address);
    bus.write32(at + 8, dep.swap_bytes());
}

/// Advance the devices by `cycles` device cycles in the machine's small
/// steps (about 16 cycles each), at whatever rate the processor has.
fn step_cycles(bus: &mut G3Bus, cycles: u32) {
    for _ in 0..cycles / 16 {
        let n = 16 * u64::from(bus.effective_mips()) * 1000 / 7_834 + 1;
        bus.advance(n as u32);
    }
}

/// The sound cell answers at its Heathrow addresses: the codec identifies
/// itself as a Screamer (the Mac OS GCAwacs plug-in gives up on any other
/// revision than 2 or 3), takes commands without staying busy, and
/// `SOUND_CONTROL` selects the rate.
#[test]
fn the_screamer_registers_answer_at_heathrow_0x14000() {
    use crate::screamer::{codec, reg, status};
    let mut bus = G3Bus::new(8);
    let base = HEATHROW_BASE + SOUND_BASE;
    let st = le_read(&mut bus, base + reg::CODEC_STATUS);
    assert_eq!(
        st,
        status::VALID | status::REVISION_SCREAMER | status::MANUFACTURER
    );
    assert_eq!((st >> 12) & 15, 3);
    // Speaker attenuation through codec register 4, as the driver writes
    // it: the busy bit set, read back clear.
    le_write(
        &mut bus,
        base + reg::CODEC_CONTROL,
        codec::BUSY | 4 << 12 | 0x041,
    );
    assert_eq!(
        le_read(&mut bus, base + reg::CODEC_CONTROL) & codec::BUSY,
        0
    );
    assert_eq!(bus.screamer.regs[4], 0x041);
    le_write(&mut bus, base + reg::SOUND_CONTROL, 2 << 8 | 0x11);
    assert_eq!(bus.screamer.rate(), 22_050);
    assert_eq!(le_read(&mut bus, base + reg::SOUND_CONTROL), 2 << 8 | 0x11);
    le_write(&mut bus, base + reg::BYTE_SWAP, 1);
    assert!(bus.screamer.little_endian());
    assert_eq!(le_read(&mut bus, base + reg::BYTE_SWAP), 1);
    // The input channel's registers are a DBDMA channel of their own.
    let inp = HEATHROW_BASE + SOUND_DMA_BASE[1];
    le_write(&mut bus, inp + 0x0C, 0x4000);
    assert_eq!(le_read(&mut bus, inp + 0x0C), 0x4000);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + SOUND_DMA_BASE[0] + 0x0C),
        0
    );
}

/// The Mac OS sound driver's output program on DBDMA channel 8, as it was
/// seen running: a ring of two halves, each a LOAD_QUAD of the codec's
/// frame counter, OUTPUT descriptors over that half of the buffer and a
/// STORE_QUAD that interrupts, with a branch back to the top at the end.
/// The codec takes the frames at its sample rate in device time, the
/// interrupts arrive on Heathrow line 8 once per half, and the samples come
/// out at the host rate.
#[test]
fn dbdma_channel_8_plays_the_ring_buffer_at_the_sample_rate() {
    use crate::dbdma::{cmd, status};
    use crate::screamer::reg;
    let mut bus = G3Bus::new(8);
    bus.mips = 100;
    let ch = HEATHROW_BASE + SOUND_DMA_BASE[0];
    let cell = HEATHROW_BASE + SOUND_BASE;
    // The ring: 64 frames at 0xA000; frame n is (n, -n), big-endian.
    const HALF: u32 = 32;
    for n in 0..2 * HALF {
        bus.write32(0xA000 + 4 * n, n << 16 | (0x1_0000 - n) & 0xFFFF);
    }
    let key = 6 << 8;
    let int_always = 3 << 4;
    let branch_always = 3 << 2;
    let mut at = 0xB000;
    for half in 0..2 {
        desc(
            &mut bus,
            at,
            cmd::LOAD_QUAD << 12 | key,
            4,
            cell + reg::FRAME_COUNT,
        );
        // Two OUTPUT descriptors a half, the way the driver splits it.
        let buf = 0xA000 + half * HALF * 4;
        desc(&mut bus, at + 16, cmd::OUTPUT_LAST << 12, 80, buf);
        desc(&mut bus, at + 32, cmd::OUTPUT_LAST << 12, 48, buf + 80);
        desc_dep(
            &mut bus,
            at + 48,
            cmd::STORE_QUAD << 12 | key | int_always,
            4,
            0xBFFC,
            half,
        );
        at += 64;
    }
    desc_dep(&mut bus, at, cmd::NOP << 12 | branch_always, 0, 0, 0xB000);
    le_write(&mut bus, HEATHROW_BASE + 0x24, 1 << irq::SOUND_OUT_DMA);
    le_write(&mut bus, ch + 0x0C, 0xB000);
    le_write(&mut bus, ch, (status::RUN << 16) | status::RUN);
    assert!(bus.sound_dma[0].running());
    assert_eq!(bus.sound_boost, SOUND_BOOST_CYCLES, "a sound is starting");
    assert_eq!(bus.effective_mips(), REAL_MIPS);
    assert_eq!(bus.screamer.frames_played, 0, "nothing before its time");
    assert_eq!(
        le_read(&mut bus, 0xB008),
        0,
        "the frame counter at the start"
    );
    bus.screamer.drain(&mut Vec::new());

    // Half a ring's time at 44,100 Hz: 32 frames, 5,685 device cycles.
    let half_cycles = HALF * 7_833_600 / 44_100 + 1;
    step_cycles(&mut bus, half_cycles - 400);
    let played = bus.screamer.frames_played;
    assert!((28..32).contains(&played), "{played}");
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x20),
        0,
        "no interrupt yet"
    );
    step_cycles(&mut bus, 800);
    // The first half is through: its STORE_QUAD wrote 0 and interrupted,
    // and the second half's LOAD_QUAD stamped the frame count.
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x20),
        1 << irq::SOUND_OUT_DMA
    );
    assert!(bus.irq_pending());
    assert_eq!(le_read(&mut bus, 0xB040 + 8), HALF, "frames played so far");
    le_write(&mut bus, HEATHROW_BASE + 0x28, 1 << irq::SOUND_OUT_DMA);
    // The pulse ends; the next half raises the line again.
    step_cycles(&mut bus, DMA_PULSE_CYCLES + 64);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x2C),
        0,
        "the line is low again"
    );
    step_cycles(&mut bus, half_cycles);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + 0x20),
        1 << irq::SOUND_OUT_DMA
    );
    assert_eq!(bus.read32(0xBFFC).swap_bytes(), 1, "which half finished");
    // Round the ring twenty more times: the rate holds.
    let before = bus.screamer.frames_played;
    step_cycles(&mut bus, 40 * half_cycles);
    let played = bus.screamer.frames_played - before;
    assert!(
        (1274..=1286).contains(&played),
        "{played} frames in 1280 frame times"
    );
    assert_eq!(
        le_read(&mut bus, ch + 4) & (status::RUN | status::ACTIVE | status::DEAD),
        status::RUN | status::ACTIVE
    );
    assert_eq!(bus.sound_boost, 0, "the start is over");
    assert_eq!(bus.effective_mips(), 100);

    // What the host gets: the ring's frames in order, over and over (one
    // frame late: the resampler interpolates from the frame before).
    let mut pcm = Vec::new();
    bus.screamer.drain(&mut pcm);
    assert_eq!(pcm.len() as u64, 2 * bus.screamer.frames_played);
    for (i, f) in pcm.chunks(2).enumerate().skip(1) {
        let n = ((i - 1) % (2 * HALF as usize)) as i16;
        assert_eq!((f[0], f[1]), (n, -n), "host frame {i}");
    }

    // Stopping: the channel is idle, its line is down, the host hears
    // silence at the same rate.
    le_write(&mut bus, ch, status::RUN << 16);
    assert!(!bus.sound_dma[0].running());
    step_cycles(&mut bus, 16);
    assert_eq!(le_read(&mut bus, HEATHROW_BASE + 0x2C), 0);
    let at_stop = bus.screamer.frames_played;
    bus.screamer.drain(&mut Vec::new());
    step_cycles(&mut bus, FRAME_CYCLES);
    assert_eq!(bus.screamer.frames_played, at_stop);
    pcm.clear();
    bus.screamer.drain(&mut pcm);
    assert!((2 * 730..=2 * 740).contains(&pcm.len()), "{}", pcm.len());
    assert!(pcm.iter().all(|v| *v == 0));
}

/// The ROM plays the start-up chime before it has sized any RAM: the
/// program and the samples are in the ROM, and it polls the channel until
/// the program has reached its STOP.
#[test]
fn the_output_channel_plays_a_program_out_of_the_rom() {
    use crate::dbdma::{cmd, status};
    let mut bus = G3Bus::new(8);
    let rom_at = |o: u32| (o - ROM_BASE) as usize;
    let program = 0xFFF8_0000u32;
    let samples = 0xFFF8_1000u32;
    let d = |bus: &mut G3Bus, at: u32, command: u16, req: u16, address: u32| {
        let o = rom_at(at);
        bus.rom[o..o + 2].copy_from_slice(&req.to_le_bytes());
        bus.rom[o + 2..o + 4].copy_from_slice(&command.to_le_bytes());
        bus.rom[o + 4..o + 8].copy_from_slice(&address.to_le_bytes());
        bus.rom[o + 8..o + 16].fill(0);
    };
    d(&mut bus, program, cmd::OUTPUT_LAST << 12, 400, samples);
    d(&mut bus, program + 16, cmd::STOP << 12, 0, 0);
    for n in 0..100usize {
        let o = rom_at(samples) + 4 * n;
        bus.rom[o..o + 4].copy_from_slice(&[0x10, n as u8, 0xF0, n as u8]);
    }
    // 22,050 Hz, as the ROM sets it.
    le_write(&mut bus, HEATHROW_BASE + SOUND_BASE, 2 << 8);
    let ch = HEATHROW_BASE + SOUND_DMA_BASE[0];
    le_write(&mut bus, ch + 0x0C, program);
    le_write(&mut bus, ch, (status::RUN << 16) | status::RUN);
    assert_eq!(
        le_read(&mut bus, ch + 4) & (status::DEAD | status::ACTIVE),
        status::ACTIVE
    );
    // 100 frames at 22,050 Hz are 35,527 device cycles.
    step_cycles(&mut bus, 30_000);
    assert_ne!(
        le_read(&mut bus, ch + 4) & status::ACTIVE,
        0,
        "still playing"
    );
    step_cycles(&mut bus, 8_000);
    assert_eq!(
        le_read(&mut bus, ch + 4) & (status::DEAD | status::ACTIVE),
        0
    );
    assert_eq!(bus.screamer.frames_played, 100);
    assert_eq!(le_read(&mut bus, ch + 0x0C), program + 16);
    let mut pcm = Vec::new();
    bus.screamer.drain(&mut pcm);
    // Twice the frames at the host rate (the resampler holds the last
    // frame back for the one that never comes).
    assert!(pcm.len() >= 2 * 200, "{}", pcm.len());
    assert!(pcm.contains(&0x1062) && pcm.contains(&(0xF062u16 as i16)));
}

/// The Mac OS serial driver starts a receive program on a port's DBDMA
/// channel and, to see how far it got, sets FLUSH and waits for the status
/// (with ACTIVE) to appear in the descriptor in flight. Nothing is ever
/// received, but the channel has to be there.
#[test]
fn a_serial_receive_channel_answers_a_flush_with_the_descriptor_status() {
    use crate::dbdma::{cmd, status};
    let mut bus = G3Bus::new(8);
    // Channel A receive.
    let ch = HEATHROW_BASE + SCC_DMA_BASE + 0x100;
    desc(&mut bus, 0x9000, cmd::INPUT_MORE << 12, 256, 0xA000);
    desc_dep(&mut bus, 0x9010, cmd::NOP << 12 | 3 << 2, 0, 0, 0x9000);
    bus.write32(0x900C, 0);
    le_write(&mut bus, ch + 0x0C, 0x9000);
    le_write(&mut bus, ch, (status::RUN << 16) | status::RUN);
    assert_eq!(
        le_read(&mut bus, ch + 4) & (status::RUN | status::ACTIVE),
        status::RUN | status::ACTIVE
    );
    assert_eq!(
        le_read(&mut bus, 0x900C),
        0,
        "nothing received, nothing written"
    );
    le_write(&mut bus, ch, (status::FLUSH << 16) | status::FLUSH);
    assert_eq!(
        le_read(&mut bus, ch + 4) & status::FLUSH,
        0,
        "the flush is done"
    );
    let word = le_read(&mut bus, 0x900C);
    assert_eq!(word & 0xFFFF, 256, "the residual count: all of it");
    assert_ne!(word >> 16 & status::ACTIVE, 0, "the status, with ACTIVE");
    // Transmit: the bytes go nowhere and the program runs to its STOP.
    let tx = HEATHROW_BASE + SCC_DMA_BASE;
    desc(
        &mut bus,
        0x9100,
        cmd::OUTPUT_LAST << 12 | 3 << 4,
        16,
        0xA000,
    );
    desc(&mut bus, 0x9110, cmd::STOP << 12, 0, 0);
    le_write(&mut bus, HEATHROW_BASE + 0x24, 1 << irq::SCC_DMA);
    le_write(&mut bus, tx + 0x0C, 0x9100);
    le_write(&mut bus, tx, (status::RUN << 16) | status::RUN);
    assert_eq!(le_read(&mut bus, tx + 4) & status::ACTIVE, 0);
    assert_eq!(le_read(&mut bus, tx + 0x0C), 0x9110);
    assert_eq!(le_read(&mut bus, HEATHROW_BASE + 0x20), 1 << irq::SCC_DMA);
}

/// The ways the Mac OS's ATI accelerator (loaded with extensions on) uses
/// the drawing engine, as seen from its register writes: directions set
/// through the combined `GUI_TRAJ_CNTL`, 16-bit pixels big-endian in video
/// RAM, fills started by `DST_WIDTH` alone, a pseudo-draw that only loads
/// the block-write colour, the FIFO depth in `GUI_STAT`, and pixels sent
/// through `HOST_DATA` in the big-endian aperture.
#[test]
fn the_ati_engine_draws_what_the_mac_os_accelerator_sends() {
    use crate::ati2d::{reg as e, MIX_D, MIX_S, SRC_FRGD_CLR, SRC_HOST};
    let mut a = ati::AtiRage::new(2);
    // 640 x 480 at 15 bits (two bytes a pixel), the surface at 0x700.
    let off_pitch = ((640 / 8) << 22) | (0x700 / 8);
    let px = |a: &ati::AtiRage, x: usize, y: usize| {
        let o = 0x700 + (y * 640 + x) * 2;
        u16::from_be_bytes([a.vram[o], a.vram[o + 1]])
    };
    ati_w32(&mut a, e::DST_OFF_PITCH, off_pitch);
    ati_w32(&mut a, e::SC_LEFT_RIGHT, 639 << 16);
    ati_w32(&mut a, e::SC_TOP_BOTTOM, 479 << 16);
    ati_w32(&mut a, e::DP_WRITE_MASK, 0xFFFF_FFFF);
    ati_w32(&mut a, e::DP_PIX_WIDTH, 0x0003_0303);
    // The FIFO depth the driver sizes its host data bursts with.
    assert_eq!(
        (
            a.read(ati_reg(e::GUI_STAT + 2)),
            a.read(ati_reg(e::GUI_STAT))
        ),
        (ati::FIFO_DEPTH, 0)
    );

    // A fill as the driver sends it: colours, mixes, source, the combined
    // trajectory register (left to right, top to bottom), position, size.
    ati_w32(&mut a, e::DP_FRGD_CLR, 0x56B5_56B5);
    ati_w32(&mut a, e::SRC_CNTL, 0x40);
    ati_w32(&mut a, e::DP_MIX, MIX_S << 16 | MIX_S);
    ati_w32(&mut a, e::DP_SRC, SRC_FRGD_CLR << 8);
    ati_w32(&mut a, e::GUI_TRAJ_CNTL, 3);
    assert_eq!(a.reg32(e::DST_CNTL), 3, "the directions arrive in DST_CNTL");
    ati_w32(&mut a, e::DST_Y_X, 239 << 16 | 337);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 161 << 16 | 2);
    assert_eq!(a.engine_pixels, 322);
    assert_eq!(px(&a, 239, 337), 0x56B5, "big-endian in video RAM");
    assert_eq!(px(&a, 399, 338), 0x56B5);
    assert_eq!(
        (px(&a, 238, 337), px(&a, 400, 337), px(&a, 239, 339)),
        (0, 0, 0)
    );

    // The screen's rounded corners: rows started by DST_WIDTH, the height
    // (1) set once.
    ati_w32(&mut a, e::DP_FRGD_CLR, 0x0001_0001);
    ati_w32(&mut a, e::DST_HEIGHT, 1);
    ati_w32(&mut a, e::DST_Y_X, 635 << 16);
    ati_w32(&mut a, e::DST_WIDTH, 5);
    ati_w32(&mut a, e::DST_Y_X, 637 << 16 | 1);
    ati_w32(&mut a, e::DST_WIDTH, 3);
    assert_eq!((px(&a, 634, 0), px(&a, 635, 0), px(&a, 639, 0)), (0, 1, 1));
    assert_eq!((px(&a, 636, 1), px(&a, 637, 1), px(&a, 639, 1)), (0, 1, 1));
    assert_eq!(px(&a, 637, 2), 0, "one row each");

    // Before a block-write fill the driver loads the colour register with
    // a 4-pixel "draw" at the left edge (SRC_CNTL bit 13): no pixels.
    let before = a.engine_pixels;
    ati_w32(&mut a, e::DP_FRGD_CLR, 0x7FFF_7FFF);
    ati_w32(&mut a, e::DST_Y_X, 340);
    ati_w32(&mut a, e::SRC_CNTL, 0x2000);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 4 << 16 | 1);
    assert_eq!(a.engine_pixels, before);
    assert_eq!(px(&a, 0, 340), 0);
    ati_w32(&mut a, e::SRC_CNTL, 0x4040);
    ati_w32(&mut a, e::DST_Y_X, 298 << 16 | 340);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 2 << 16 | 1);
    assert_eq!(
        (px(&a, 298, 340), px(&a, 299, 340), px(&a, 300, 340)),
        (0x7FFF, 0x7FFF, 0)
    );

    // Pixels from the host: the draw is set up, then the words go to
    // HOST_DATA through the register copy in the big-endian aperture, in
    // memory order (two 16-bit pixels a word), clipped by the scissors.
    let host = |a: &mut ati::AtiRage, n: usize, bytes: [u8; 4]| {
        for (k, b) in bytes.iter().enumerate() {
            a.write(
                ati::Target::RegBe(0x400 + e::HOST_DATA0 + 4 * (n % 16) + k),
                *b,
            );
        }
    };
    ati_w32(&mut a, e::SRC_CNTL, 0);
    ati_w32(&mut a, e::DP_SRC, SRC_HOST << 8);
    ati_w32(&mut a, e::HOST_CNTL, 2);
    ati_w32(&mut a, e::SC_LEFT_RIGHT, 12 << 16 | 11);
    ati_w32(&mut a, e::DST_Y_X, 10 << 16 | 100);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 4 << 16 | 2);
    assert_eq!(px(&a, 11, 100), 0, "nothing until the data comes");
    host(&mut a, 0, [0x11, 0x11, 0x22, 0x22]);
    host(&mut a, 1, [0x33, 0x33, 0x44, 0x44]);
    host(&mut a, 2, [0x55, 0x55, 0x66, 0x66]);
    host(&mut a, 3, [0x77, 0x77, 0x08, 0x88]);
    host(&mut a, 4, [0x99, 0x99, 0xAA, 0xAA]); // past the end: dropped
    let row = |a: &ati::AtiRage, y: usize| [px(a, 10, y), px(a, 11, y), px(a, 12, y), px(a, 13, y)];
    assert_eq!(row(&a, 100), [0, 0x2222, 0x3333, 0]);
    assert_eq!(row(&a, 101), [0, 0x6666, 0x7777, 0]);
    assert_eq!(row(&a, 102), [0; 4]);
    // The same word, read back through the little-endian registers, is
    // the big-endian value the host stored.
    assert_eq!(a.reg32(e::HOST_DATA0), 0x1111_2222);

    // Text: one bit a pixel from the host, the foreground colour where
    // the bit is 1 and the destination kept where it is 0.
    ati_w32(&mut a, e::SC_LEFT_RIGHT, 639 << 16);
    ati_w32(&mut a, e::HOST_CNTL, 0);
    ati_w32(&mut a, e::DP_FRGD_CLR, 0x1234_1234);
    ati_w32(&mut a, e::DP_MIX, MIX_S << 16 | MIX_D);
    ati_w32(&mut a, e::DP_SRC, 2 << 16 | SRC_FRGD_CLR << 8);
    ati_w32(&mut a, e::DST_Y_X, 16 << 16 | 200);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 16 << 16 | 2);
    host(&mut a, 0, [0x80, 0x01, 0xC0, 0x00]);
    assert_eq!(
        (px(&a, 16, 200), px(&a, 17, 200), px(&a, 31, 200)),
        (0x1234, 0, 0x1234)
    );
    assert_eq!(
        (px(&a, 16, 201), px(&a, 17, 201), px(&a, 18, 201)),
        (0x1234, 0x1234, 0)
    );
}

/// The Mac OS driver's drags (the translucent icon and the restore of what
/// was under it) send narrow host draws one word at a time to `HOST_DATA0`
/// in the little-endian register block, with `HOST_CNTL` bit 1 set: the
/// pixels are the bytes in address order, as through the big-endian
/// aperture. The wide draws use the aperture after a `dcbz` of its line,
/// whose zeros must not reach the chip (`Bus::is_device`).
#[test]
fn host_data_through_the_little_endian_registers_draws_too() {
    use crate::ati2d::{reg as e, MIX_S, SRC_HOST};
    let mut a = ati::AtiRage::new(2);
    let off_pitch = ((640 / 8) << 22) | (0x700 / 8);
    let px = |a: &ati::AtiRage, x: usize, y: usize| {
        let o = 0x700 + (y * 640 + x) * 2;
        u16::from_be_bytes([a.vram[o], a.vram[o + 1]])
    };
    ati_w32(&mut a, e::DST_OFF_PITCH, off_pitch);
    ati_w32(&mut a, e::SC_LEFT_RIGHT, 639 << 16);
    ati_w32(&mut a, e::SC_TOP_BOTTOM, 479 << 16);
    ati_w32(&mut a, e::DP_WRITE_MASK, 0xFFFF_FFFF);
    ati_w32(&mut a, e::DP_PIX_WIDTH, 0x0003_0303);
    ati_w32(&mut a, e::DP_MIX, MIX_S << 16 | MIX_S);
    ati_w32(&mut a, e::DP_SRC, SRC_HOST << 8);
    ati_w32(&mut a, e::HOST_CNTL, 2);
    ati_w32(&mut a, e::GUI_TRAJ_CNTL, 3);
    // A 4 x 1 draw at (572, 447), as in a drag on Mac OS 9.2.2.
    ati_w32(&mut a, e::DST_Y_X, 572 << 16 | 447);
    ati_w32(&mut a, e::DST_HEIGHT_WIDTH, 4 << 16 | 1);
    let le = |a: &mut ati::AtiRage, bytes: [u8; 4]| {
        for (k, b) in bytes.iter().enumerate() {
            a.write(ati::Target::Reg(0x400 + e::HOST_DATA0 + k), *b);
        }
    };
    le(&mut a, [0x1C, 0xEB, 0x21, 0x0C]);
    le(&mut a, [0x21, 0x0C, 0x21, 0x0C]);
    assert_eq!(
        [
            px(&a, 572, 447),
            px(&a, 573, 447),
            px(&a, 574, 447),
            px(&a, 575, 447)
        ],
        [0x1CEB, 0x210C, 0x210C, 0x210C]
    );
    assert_eq!(a.engine_pixels, 4);
    // Words past the end of the draw are dropped.
    le(&mut a, [0x7F, 0xFF, 0x7F, 0xFF]);
    assert_eq!((px(&a, 576, 447), px(&a, 572, 448)), (0, 0));
}

/// The DDC EEPROM through `GP_IO` as the Mac OS driver reaches it: SCL on
/// pin 12 (sense line B) and SDA on pin 13 (sense line A), each pulled low
/// by setting its direction bit and released by clearing it; the EDID
/// comes back on pin 13.
#[test]
fn the_edid_is_read_through_gp_io() {
    let mut a = ati::AtiRage::new(2);
    let image = a.ddc.image.clone();
    // Line levels to a GP_IO value: a low line is driven (direction set,
    // data clear), a high one released.
    let set = |a: &mut ati::AtiRage, scl: bool, sda: bool| {
        let dir = if scl { 0 } else { ati::DDC_SCL } | if sda { 0 } else { ati::DDC_SDA };
        ati_w32(a, ati::reg::GP_IO, dir << 16);
    };
    let sda = |a: &mut ati::AtiRage| {
        let lo = a.read(ati_reg(ati::reg::GP_IO));
        let hi = a.read(ati_reg(ati::reg::GP_IO + 1));
        (u32::from(hi) << 8 | u32::from(lo)) & ati::DDC_SDA != 0
    };
    let send = |a: &mut ati::AtiRage, b: u8| -> bool {
        for k in 0..8 {
            let bit = b & (0x80 >> k) != 0;
            set(a, false, bit);
            set(a, true, bit);
            set(a, false, bit);
        }
        set(a, false, true);
        set(a, true, true);
        let ack = !sda(a);
        set(a, false, true);
        ack
    };
    // START, address, pointer 0, repeated START, read address.
    set(&mut a, true, true);
    set(&mut a, true, false);
    set(&mut a, false, false);
    assert!(send(&mut a, 0xA0), "the EEPROM answers at $A0");
    assert!(send(&mut a, 0x00));
    set(&mut a, false, true);
    set(&mut a, true, true);
    set(&mut a, true, false);
    set(&mut a, false, false);
    assert!(send(&mut a, 0xA1));
    let mut got = Vec::new();
    for n in 0..128 {
        let mut v = 0u8;
        for _ in 0..8 {
            set(&mut a, false, true);
            set(&mut a, true, true);
            v = v << 1 | u8::from(sda(&mut a));
            set(&mut a, false, true);
        }
        let last = n == 127;
        set(&mut a, false, last);
        set(&mut a, true, last);
        set(&mut a, false, last);
        got.push(v);
    }
    set(&mut a, false, false);
    set(&mut a, true, false);
    set(&mut a, true, true);
    assert_eq!(got, image);
    // A monitor without DDC: nobody answers.
    a.ddc.image.clear();
    set(&mut a, true, false);
    set(&mut a, false, false);
    assert!(!send(&mut a, 0xA0));
}
