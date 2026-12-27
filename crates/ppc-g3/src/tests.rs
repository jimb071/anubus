use super::*;
use ppc_core::Bus;

fn d(op: u32, rd: u32, ra: u32, imm: u32) -> u32 {
    op << 26 | rd << 21 | ra << 16 | (imm & 0xFFFF)
}
fn x(rd: u32, ra: u32, rb: u32, xo: u32) -> u32 {
    31 << 26 | rd << 21 | ra << 16 | rb << 11 | xo << 1
}
const B_SELF: u32 = 18 << 26;

/// A machine whose ROM holds `prog` at the reset vector.
fn with_program(prog: &[u32]) -> BeigeG3 {
    let mut m = BeigeG3::new(8);
    let mut rom = vec![0u8; ROM_SIZE];
    let at = 0x30_0100;
    for (k, w) in prog.iter().enumerate() {
        rom[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
    }
    assert!(m.load_rom(&rom));
    m
}

#[test]
fn the_reset_vector_runs_rom_code_that_writes_the_serial_console() {
    let mut m = with_program(&[
        d(15, 3, 0, 0xF301), // lis r3,0xF301
        d(24, 3, 3, 0x3030), // ori r3,r3,0x3030: SCC channel A data
        d(14, 4, 0, u32::from(b'O')),
        d(38, 4, 3, 0), // stb r4,0(r3)
        d(14, 4, 0, u32::from(b'K')),
        d(38, 4, 3, 0),
        B_SELF,
    ]);
    assert_eq!(m.cpu.pc, 0xFFF0_0100);
    m.run(20);
    assert_eq!(m.console_text(), "OK");
    assert_eq!(m.bus.scc.take_tx_bytes(1), b"OK");
}

#[test]
fn grackle_config_cycles_identify_the_bridge_and_heathrow_in_both_maps() {
    // stwbrx/lwbrx as Open Firmware does them: the PCI value is little-endian.
    let mut m = with_program(&[
        d(15, 5, 0, 0xFEC0), // r5 = CONFIG_ADDR (map B)
        d(15, 6, 0, 0x8000), // r6 = enable, bus 0, dev 0, reg 0
        x(6, 0, 5, 662),     // stwbrx r6,0,r5
        d(15, 7, 0, 0xFEE0), // r7 = CONFIG_DATA
        x(8, 0, 7, 534),     // lwbrx r8,0,r7
        d(15, 6, 0, 0x8000),
        d(24, 6, 6, 16 << 11), // device 16 (Heathrow)
        x(6, 0, 5, 662),
        x(9, 0, 7, 534), // lwbrx r9
        d(15, 6, 0, 0x8000),
        d(24, 6, 6, 5 << 11), // device 5: nothing there
        x(6, 0, 5, 662),
        x(10, 0, 7, 534),
        B_SELF,
    ]);
    m.run(14);
    assert_eq!(m.cpu.gpr[8], 0x0002_1057, "MPC106: device 2, vendor 1057");
    assert_eq!(
        m.cpu.gpr[9], 0x0010_106B,
        "Heathrow: device 0x10, vendor 106B"
    );
    assert_eq!(m.cpu.gpr[10], 0xFFFF_FFFF, "empty slot");
    // Map A answers at 0x80000CF8 / 0x80000CFC through the bus API.
    let b = &mut m.bus;
    b.write32(GRACKLE_ADDR_A, 0x8000_0000u32.swap_bytes());
    assert_eq!(b.read32(GRACKLE_DATA_A).swap_bytes(), 0x0002_1057);
    // Heathrow's BAR0 reads back the base; the ID registers are read-only.
    b.write32(
        GRACKLE_ADDR_A,
        (0x8000_0000u32 | 16 << 11 | 0x10).swap_bytes(),
    );
    assert_eq!(b.read32(GRACKLE_DATA_A).swap_bytes(), HEATHROW_BASE);
    b.write32(GRACKLE_ADDR_A, (0x8000_0000u32 | 16 << 11).swap_bytes());
    b.write32(GRACKLE_DATA_A, 0u32);
    assert_eq!(b.read32(GRACKLE_DATA_A).swap_bytes(), 0x0010_106B);
}

#[test]
fn heathrow_interrupts_drive_the_cpu_external_exception() {
    let mut m = with_program(&[B_SELF]);
    // Unmask the SCC channel A interrupt (bank 0, bit 16): enable at +0x24, little-endian.
    m.bus
        .write32(HEATHROW_BASE + 0x24, (1u32 << irq::SCC_A).swap_bytes());
    m.cpu.msr |= ppc_core::msr::EE;
    m.run(300);
    assert_eq!(m.cpu.pc & 0xFFFF, 0x0100, "no interrupt yet: the loop runs");
    m.bus.set_irq(irq::SCC_A, true);
    assert!(m.bus.irq_pending());
    m.cpu.ext_irq = m.bus.irq_pending();
    m.cpu.step(&mut m.bus);
    assert_eq!(m.cpu.pc, 0xFFF0_0500, "external interrupt vector, IP set");
    assert_eq!(m.cpu.srr0, 0xFFF0_0100);
    // Acknowledge: the latched event clears, the level stays.
    m.bus.set_irq(irq::SCC_A, false);
    m.bus
        .write32(HEATHROW_BASE + 0x28, (1u32 << irq::SCC_A).swap_bytes());
    assert!(!m.bus.irq_pending());
    assert_eq!(m.bus.read32(HEATHROW_BASE + 0x20), 0);
}

#[test]
fn nvram_via_and_feature_control_registers_answer() {
    let mut m = BeigeG3::new(1);
    let b = &mut m.bus;
    b.write8(HEATHROW_BASE + 0x60000 + 16 * 5, 0xA5);
    assert_eq!(b.read8(HEATHROW_BASE + 0x60000 + 16 * 5), 0xA5);
    assert_eq!(b.nvram[5], 0xA5);
    // VIA register 2 (DDRB) at +0x400.
    b.write8(HEATHROW_BASE + 0x16000 + 0x400, 0x38);
    assert_eq!(b.read8(HEATHROW_BASE + 0x16000 + 0x400), 0x38);
    b.write32(HEATHROW_BASE + 0x38, 0x1234_5678u32.swap_bytes());
    assert_eq!(b.read32(HEATHROW_BASE + 0x38), 0x7856_3412);
}

#[test]
fn ram_rom_and_unmapped_space() {
    let mut m = BeigeG3::new(2);
    m.bus.write32(0x1F_FFFC, 0xDEAD_BEEF);
    assert_eq!(m.bus.read32(0x1F_FFFC), 0xDEAD_BEEF);
    assert_eq!(m.bus.read8(0x20_0000), 0xFF, "past the RAM");
    assert_eq!(m.bus.unmapped, vec![(0x20_0000, false)]);
    assert!(!m.load_rom(&vec![0; ROM_SIZE + 1]));
    assert!(m.load_rom(&[1, 2, 3, 4]));
    assert_eq!(
        m.bus.read32(0xFFFF_FFFC),
        0x0102_0304,
        "a small ROM sits at the top"
    );
    m.bus.write8(0xFFFF_FFFF, 0);
    assert_eq!(m.bus.read8(0xFFFF_FFFF), 4, "the ROM is read-only");
}

/// Write a Grackle register the way the firmware does (a byte-reversed word
/// to CONFIG_ADDR, then to CONFIG_DATA).
fn grackle_write(b: &mut G3Bus, reg: u32, v: u32) {
    b.write32(GRACKLE_ADDR_B, (0x8000_0000u32 | reg).swap_bytes());
    b.write32(GRACKLE_DATA_B, v.swap_bytes());
}

fn grackle_read(b: &mut G3Bus, reg: u32) -> u32 {
    b.write32(GRACKLE_ADDR_B, (0x8000_0000u32 | reg).swap_bytes());
    b.read32(GRACKLE_DATA_B).swap_bytes()
}

#[test]
fn grackle_memory_configuration_registers_latch_what_the_firmware_writes() {
    let mut m = BeigeG3::new(64);
    let b = &mut m.bus;
    // Starting/ending address registers, extended addresses, bank enable, PICR1/2, MCCR1.
    for (reg, v) in [
        (0x80, 0x0300_0000),
        (0x88, 0x0300_0000),
        (0x90, 0x0300_03FF),
        (0x98, 0),
        (0xA0, 0x0000_0001),
        (0xA8, 0x0004_0E0E),
        (0xAC, 0xC247_0284),
        (0xF0, 0x2310_0000),
    ] {
        grackle_write(b, reg, v);
        assert_eq!(grackle_read(b, reg), v, "register {reg:#x}");
    }
    // A byte write changes one lane only: bank enable bits 0-7 are byte 0 of 0xA0.
    b.write32(GRACKLE_ADDR_B, (0x8000_0000u32 | 0xA0).swap_bytes());
    b.write8(GRACKLE_DATA_B, 0x81);
    assert_eq!(grackle_read(b, 0xA0), 0x81);
    b.write8(GRACKLE_DATA_B + 3, 0x12);
    assert_eq!(grackle_read(b, 0xA0), 0x1200_0081);
    // The registers show up in the log in order.
    assert_eq!(b.grackle_log[0], (0x80, 0x0300_0000));
    // The ID registers do not change.
    assert_eq!(grackle_read(b, 0), 0x0002_1057);
}

#[test]
fn the_dimms_describe_the_ram_to_the_firmware() {
    let m = BeigeG3::new(64);
    let spd = m.bus.cuda.dimms[0].as_ref().expect("a DIMM in slot 0");
    assert_eq!(
        (spd[2], spd[3], spd[4], spd[17]),
        (4, 12, 9, 4),
        "64 MB SDRAM"
    );
    assert!(m.bus.cuda.dimms[1].is_none());
    // 96 MB = 64 + 32 in two slots.
    let m = BeigeG3::new(96);
    assert!(m.bus.cuda.dimms[0].is_some() && m.bus.cuda.dimms[1].is_some());
}

#[test]
fn the_heathrow_event_register_latches_edges_and_can_be_acknowledged_while_the_line_is_high() {
    // Open Firmware's `quit` reads the event register and writes it to the
    // clear register until it reads zero; a line that stays asserted must
    // not set its event again.
    let mut m = BeigeG3::new(1);
    let b = &mut m.bus;
    let bit = 1u32 << irq::VIA;
    b.write32(HEATHROW_BASE + 0x24, bit.swap_bytes());
    b.set_irq(irq::VIA, true);
    assert_eq!(b.read32(HEATHROW_BASE + 0x20).swap_bytes(), bit, "event");
    assert_eq!(b.read32(HEATHROW_BASE + 0x2C).swap_bytes(), bit, "level");
    assert!(b.irq_pending());
    b.write32(HEATHROW_BASE + 0x28, bit.swap_bytes());
    b.set_irq(irq::VIA, true); // still asserted: no new edge
    assert_eq!(b.read32(HEATHROW_BASE + 0x20), 0, "acknowledged");
    assert_eq!(b.read32(HEATHROW_BASE + 0x2C).swap_bytes(), bit);
    assert!(!b.irq_pending());
    b.set_irq(irq::VIA, false);
    b.set_irq(irq::VIA, true);
    assert_eq!(
        b.read32(HEATHROW_BASE + 0x20).swap_bytes(),
        bit,
        "next edge"
    );
}

/// A configuration register of a PCI device, through Grackle's map B.
fn pci_read(b: &mut G3Bus, dev: u32, reg: u32) -> u32 {
    grackle_read(b, dev << 11 | reg)
}

fn pci_write(b: &mut G3Bus, dev: u32, reg: u32, v: u32) {
    grackle_write(b, dev << 11 | reg, v);
}

#[test]
fn the_ati_chip_answers_configuration_cycles_and_sizes_its_base_registers() {
    let mut m = BeigeG3::new(1);
    let b = &mut m.bus;
    assert_eq!(pci_read(b, ATI_DEV, 0), 0x4754_1002, "Rage II+, ATI");
    assert_eq!(pci_read(b, ATI_DEV, 8) >> 8, 0x03_0000, "VGA display class");
    // All ones to each register gives the size back with the type bits.
    for (reg, want) in [
        (0x10, 0xFF00_0008u32), // 16 MB, prefetchable memory
        (0x14, 0xFFFF_FF01),    // 256 bytes of I/O
        (0x18, 0xFFFF_F000),    // 4 KB of memory
        (0x1C, 0),              // not implemented
        (0x30, 0),              // no expansion ROM
    ] {
        pci_write(b, ATI_DEV, reg, 0xFFFF_FFFF);
        assert_eq!(pci_read(b, ATI_DEV, reg), want, "register {reg:#x}");
    }
    // Heathrow's register sizes its 512 KB window the same way.
    pci_write(b, HEATHROW_DEV, 0x10, 0xFFFF_FFFF);
    assert_eq!(pci_read(b, HEATHROW_DEV, 0x10), 0xFFF8_0000);
    // A device that is absent reads all ones.
    b.ati = None;
    assert_eq!(pci_read(b, ATI_DEV, 0), 0xFFFF_FFFF);
}

#[test]
fn the_ati_frame_buffer_and_registers_appear_where_the_base_registers_point() {
    let mut m = BeigeG3::new(1);
    let b = &mut m.bus;
    pci_write(b, ATI_DEV, 0x10, 0x8200_0000);
    pci_write(b, ATI_DEV, 0x14, 0x0000_0400);
    pci_write(b, ATI_DEV, 0x18, 0x8300_0000);
    // Nothing answers until memory and I/O decoding are switched on.
    assert_eq!(b.read8(0x8200_0000), 0xFF);
    assert_eq!(b.unmapped.len(), 1);
    pci_write(b, ATI_DEV, 0x04, 0x0003);
    // VRAM in both apertures; 2 MB of it, nothing behind.
    b.write8(0x8200_0010, 0x5A);
    assert_eq!(b.read8(0x8200_0010), 0x5A);
    assert_eq!(b.read8(0x8280_0010), 0x5A, "big-endian aperture");
    b.write32(0x821F_FFFC, 0x1122_3344);
    assert_eq!(b.read32(0x821F_FFFC), 0x1122_3344, "last word of 2 MB");
    b.write8(0x8220_0000, 0x77);
    assert_eq!(b.read8(0x8220_0000), 0xFF, "no memory past the VRAM");
    // The chip ID register (block 0, 0xE0) through all three windows.
    let id = |b: &mut G3Bus, a: u32| u32::from(b.read8(a)) | u32::from(b.read8(a + 1)) << 8;
    assert_eq!(id(b, 0x8200_0000 + 0x7F_FC00 + 0xE0), 0x4754);
    assert_eq!(id(b, 0x8300_0000 + 0x400 + 0xE0), 0x4754);
    assert_eq!(id(b, PCI_IO_BASE + 0x400 + 0xE0), 0x4754);
    b.write8(0x8200_0000 + 0x7F_FC00 + 0xE0, 0);
    assert_eq!(id(b, PCI_IO_BASE + 0x400 + 0xE0), 0x4754, "read-only");
    assert_eq!(b.unmapped.len(), 1, "no further stray accesses");
}

#[test]
fn the_ati_crtc_palette_and_pll_produce_a_picture() {
    let mut a = ati::AtiRage::new(2);
    assert_eq!(a.mode(), None, "no mode after reset");
    let r = |n: usize| ati::Target::Reg(0x400 + n);
    let w32 = |a: &mut ati::AtiRage, n: usize, v: u32| {
        for (k, byte) in v.to_le_bytes().iter().enumerate() {
            a.write(r(n + k), *byte);
        }
    };
    // 640 x 480, 8 bits, pitch 640, frame at VRAM offset 0x400.
    w32(
        &mut a,
        ati::reg::CRTC_H_TOTAL_DISP,
        (640 / 8 - 1) << 16 | 99,
    );
    w32(&mut a, ati::reg::CRTC_V_TOTAL_DISP, (480 - 1) << 16 | 524);
    w32(&mut a, ati::reg::CRTC_GEN_CNTL, 0x0200_0200);
    w32(
        &mut a,
        ati::reg::CRTC_OFF_PITCH,
        ((640 / 8) << 22) | (0x400 / 8),
    );
    assert_eq!(a.mode(), Some((640, 480, 8, 0x400, 640)));
    // Palette entries 0 and 1 through the DAC (index, then R, G, B).
    a.write(r(ati::reg::DAC_REGS), 0);
    for v in [0xFF, 0xFF, 0xFF, 0x11, 0x22, 0x33] {
        a.write(r(ati::reg::DAC_REGS + 1), v);
    }
    a.write(r(ati::reg::DAC_REGS + 3), 1);
    let rgb: Vec<u8> = (0..3).map(|_| a.read(r(ati::reg::DAC_REGS + 1))).collect();
    assert_eq!(rgb, [0x11, 0x22, 0x33], "the DAC reads back");
    a.write(ati::Target::Vram(0x400 + 640 + 2), 1);
    let f = a.frame().expect("a picture");
    assert_eq!((f.width, f.height), (640, 480));
    assert_eq!(f.pixels[0], 0xFF_FFFF);
    assert_eq!(f.pixels[640 + 2], 0x11_2233);
    assert!(f.to_ppm().starts_with(b"P6\n640 480\n255\n"));
    // PLL register 7 through CLOCK_CNTL: select with the write bit, then data.
    a.write(r(ati::reg::CLOCK_CNTL + 1), 7 << 2 | 2);
    a.write(r(ati::reg::CLOCK_CNTL + 2), 0xA5);
    a.write(r(ati::reg::CLOCK_CNTL + 1), 7 << 2);
    a.write(r(ati::reg::CLOCK_CNTL + 2), 0x00); // write bit clear: ignored
    assert_eq!(a.read(r(ati::reg::CLOCK_CNTL + 2)), 0xA5);
    assert_eq!(a.pll(7), 0xA5);
    // The vertical-blank flag alternates so that waits for it end.
    let v1 = a.read(r(ati::reg::CRTC_INT_CNTL)) & 1;
    let v2 = a.read(r(ati::reg::CRTC_INT_CNTL)) & 1;
    assert_ne!(v1, v2);
}

/// Program SCC channel A for asynchronous reception (WR3 = 8 bits, enable).
fn enable_serial_receiver(b: &mut G3Bus) {
    b.write8(HEATHROW_BASE + 0x13020, 3);
    b.write8(HEATHROW_BASE + 0x13020, 0xC1);
}

fn serial_byte_waiting(b: &mut G3Bus) -> bool {
    b.read8(HEATHROW_BASE + 0x13020) & 1 != 0
}

#[test]
fn typed_serial_bytes_reach_channel_a_one_at_a_time_on_a_quiet_line() {
    let mut m = BeigeG3::new(1);
    m.serial_send("ab");
    // The receiver is off: nothing is delivered (and nothing is lost).
    m.bus.advance(4_000_000);
    assert!(!serial_byte_waiting(&mut m.bus));
    enable_serial_receiver(&mut m.bus);
    m.bus.advance(4_000_000);
    assert!(serial_byte_waiting(&mut m.bus));
    // The second byte waits until the first was read and the line was quiet.
    m.bus.advance(4_000_000);
    assert_eq!(m.bus.read8(HEATHROW_BASE + 0x13030), b'a');
    assert!(!serial_byte_waiting(&mut m.bus));
    m.bus.advance(1_000);
    assert!(!serial_byte_waiting(&mut m.bus), "not yet quiet");
    m.bus.advance(4_000_000);
    assert_eq!(m.bus.read8(HEATHROW_BASE + 0x13030), b'b');
    // Output written to channel A is the console.
    m.bus.write8(HEATHROW_BASE + 0x13030, b'>');
    assert_eq!(m.console_text(), ">");
}

#[test]
fn a_channel_reset_does_not_lose_the_typed_byte() {
    let mut m = BeigeG3::new(1);
    enable_serial_receiver(&mut m.bus);
    m.serial_send("x");
    m.bus.advance(4_000_000);
    assert!(serial_byte_waiting(&mut m.bus));
    // WR9: reset both channels (the firmware does this when it opens ttya).
    m.bus.write8(HEATHROW_BASE + 0x13020, 9);
    m.bus.write8(HEATHROW_BASE + 0x13020, 0xC0);
    assert!(!serial_byte_waiting(&mut m.bus));
    enable_serial_receiver(&mut m.bus);
    m.bus.advance(4_000_000);
    assert_eq!(m.bus.read8(HEATHROW_BASE + 0x13030), b'x');
}

#[test]
fn plain_text_applies_the_line_editor_escape_sequences() {
    // What Open Firmware sends when "dev" is typed at the prompt: each
    // character is inserted at the cursor after a carriage return.
    let raw = b"\x0c\x07\r\nOpen Firmware, 2.0f1\0\r\n ok\r\n0 > \r\x1b[4C\x1b[J\
\x1b[1@d\r\x1b[5C\x1b[1@e\r\x1b[6C\x1b[1@v\r\x1b[7C\r\n ok\r\n0 > ";
    assert_eq!(
        plain_text(raw),
        "\nOpen Firmware, 2.0f1\n ok\n0 > dev\n ok\n0 >"
    );
    // Cursor left, delete and erase to the end of the line.
    assert_eq!(plain_text(b"abcdef\x1b[3D\x1b[1Pxy\x1b[K"), "abcxy");
    assert_eq!(plain_text(b"ab\x08c"), "ac");
}

#[test]
fn open_firmware_variables_are_stored_in_nvram() {
    let mut m = BeigeG3::new(1);
    assert_eq!(m.of_variables(), None, "blank NVRAM");
    assert!(m.set_of_variables(&[("output-device", "ttya"), ("auto-boot?", "false")]));
    let c = m.of_variables().expect("a valid block");
    assert_eq!(c.get("output-device").as_deref(), Some("ttya"));
    assert_eq!(
        c.get("input-device").as_deref(),
        Some("kbd"),
        "default kept"
    );
    assert_eq!(c.get("auto-boot?").as_deref(), Some("false"));
    // A second call keeps what the first one stored.
    assert!(m.set_of_variables(&[("input-device", "ttya")]));
    let c = m.of_variables().unwrap();
    assert_eq!(c.get("output-device").as_deref(), Some("ttya"));
    assert_eq!(c.get("input-device").as_deref(), Some("ttya"));
    // A bad name changes nothing.
    assert!(!m.set_of_variables(&[("boot-device", "hd"), ("bogus", "1")]));
    assert_eq!(m.of_variables(), Some(c));
    // The guest sees the block through Heathrow (one byte per 16).
    let magic = u16::from(m.bus.read8(HEATHROW_BASE + 0x60000 + 16 * 0x1800)) << 8
        | u16::from(m.bus.read8(HEATHROW_BASE + 0x60000 + 16 * 0x1801));
    assert_eq!(magic, 0x1275);
}

#[test]
fn held_keys_are_visible_to_the_firmware_through_the_adb_keyboard() {
    let mut m = BeigeG3::new(8);
    m.hold_keys(&ADB_OPEN_FIRMWARE);
    assert_eq!(m.bus.cuda.adb.pending_input_address(), Some(2));
}

// ---- ATA cells and DBDMA through the bus ----------------------------------------

/// A register of ATA cell `cell` (register index 0-7, or 0x16).
fn ata_reg(cell: usize, reg: u32) -> u32 {
    HEATHROW_BASE + ATA_BASE[cell] + (reg << 4)
}

/// A DBDMA register of cell `cell`.
fn dma_reg(cell: usize, reg: u32) -> u32 {
    HEATHROW_BASE + ATA_DMA_BASE[cell] + reg
}

/// Heathrow's little-endian registers are written byte-swapped by the CPU.
fn le_write(bus: &mut G3Bus, pa: u32, v: u32) {
    bus.write32(pa, v.swap_bytes());
}

fn le_read(bus: &mut G3Bus, pa: u32) -> u32 {
    bus.read32(pa).swap_bytes()
}

fn disk(sectors: usize) -> Vec<u8> {
    (0..sectors * 512)
        .map(|i| (i / 512) as u8 ^ (i as u8))
        .collect()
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

/// The task file of cell 0 through the Heathrow address space: IDENTIFY and
/// a PIO read with 16-bit data accesses in disk byte order, the drive's
/// interrupt in Heathrow's event register, and the timing register.
#[test]
fn the_ata_cell_answers_at_its_heathrow_addresses() {
    let mut bus = G3Bus::new(16);
    let image = disk(32);
    bus.attach_disk(0, 0, image.clone());
    // The signature after reset; cell 1 is empty.
    assert_eq!(bus.read8(ata_reg(0, 2)), 1);
    assert_eq!(bus.read8(ata_reg(0, 7)), 0x50);
    assert_eq!(bus.read8(ata_reg(1, 7)), 0);
    // READ SECTORS: 2 sectors from LBA 3.
    le_write(&mut bus, HEATHROW_BASE + 0x24, 1 << irq::ATA0); // enable the interrupt
    bus.write8(ata_reg(0, 6), 0xE0);
    bus.write8(ata_reg(0, 2), 2);
    bus.write8(ata_reg(0, 3), 3);
    bus.write8(ata_reg(0, 4), 0);
    bus.write8(ata_reg(0, 5), 0);
    assert!(!bus.irq_pending());
    bus.write8(ata_reg(0, 7), 0x20);
    assert!(!bus.irq_pending(), "the drive takes its time");
    assert_eq!(bus.ata_busy[0], ATA_COMMAND_CYCLES);
    drive_done(&mut bus);
    assert!(
        bus.irq_pending(),
        "the drive's interrupt reaches the CPU line"
    );
    assert_ne!(
        le_read(&mut bus, HEATHROW_BASE + 0x20) & (1 << irq::ATA0),
        0
    );
    assert_eq!(
        bus.read8(ata_reg(0, 0x16)),
        0x58,
        "the alternate status keeps it"
    );
    assert_eq!(bus.read8(ata_reg(0, 7)), 0x58);
    // 16-bit reads give the two bytes in the order they are on the disk.
    let mut got = Vec::new();
    for _ in 0..512 {
        got.extend(bus.read16(ata_reg(0, 0)).to_be_bytes());
    }
    assert_eq!(got, image[3 * 512..5 * 512]);
    assert_eq!(bus.read8(ata_reg(0, 7)), 0x50);
    // A 32-bit access to the data register moves four bytes of the stream.
    bus.write8(ata_reg(0, 2), 1);
    bus.write8(ata_reg(0, 3), 9);
    bus.write8(ata_reg(0, 7), 0x20);
    let first = bus.read32(ata_reg(0, 0)).to_be_bytes();
    assert_eq!(first, image[9 * 512..9 * 512 + 4]);
    // The timing configuration register latches (little-endian).
    le_write(&mut bus, HEATHROW_BASE + ATA_BASE[0] + 0x200, 0x0000_0526);
    assert_eq!(
        le_read(&mut bus, HEATHROW_BASE + ATA_BASE[0] + 0x200),
        0x526
    );
    // The access log (with tracing on).
    bus.trace_io = true;
    bus.write8(ata_reg(0, 6), 0xA0);
    assert_eq!(bus.ata_log.last(), Some(&('W', ATA_BASE[0] + 0x60, 0xA0)));
}

/// READ DMA and WRITE DMA on cell 1 with descriptors in guest memory: the
/// DBDMA registers at `+0x8C00`, the data in RAM, residual counts written
/// back, and both interrupts (drive 14, DBDMA 3) latched by Heathrow.
#[test]
fn dma_transfers_run_through_the_cell_s_dbdma_channel() {
    use crate::dbdma::{cmd, reg, status};
    let mut bus = G3Bus::new(16);
    let image = disk(64);
    bus.attach_disk(1, 0, image.clone());
    let desc = |bus: &mut G3Bus, at: u32, command: u16, req: u16, address: u32| {
        bus.write32(at, (u32::from(req) | u32::from(command) << 16).swap_bytes());
        bus.write32(at + 4, address.swap_bytes());
        bus.write32(at + 8, 0);
        bus.write32(at + 12, 0xEEEE_EEEE);
    };
    let int_always = 3 << 4;
    desc(&mut bus, 0x1000, cmd::INPUT_MORE << 12, 1024, 0x8000);
    desc(
        &mut bus,
        0x1010,
        (cmd::INPUT_LAST << 12) | int_always,
        1024,
        0x8400,
    );
    desc(&mut bus, 0x1020, cmd::STOP << 12, 0, 0);
    // READ DMA: 4 sectors from LBA 40.
    bus.write8(ata_reg(1, 6), 0xE0);
    bus.write8(ata_reg(1, 2), 4);
    bus.write8(ata_reg(1, 3), 40);
    bus.write8(ata_reg(1, 4), 0);
    bus.write8(ata_reg(1, 5), 0);
    bus.write8(ata_reg(1, 7), 0xC8);
    assert_eq!(
        bus.read8(ata_reg(1, 0x16)) & 0x08,
        0x08,
        "data waiting for DMA"
    );
    le_write(&mut bus, dma_reg(1, reg::COMMAND_PTR_LO), 0x1000);
    assert_eq!(le_read(&mut bus, dma_reg(1, reg::COMMAND_PTR_LO)), 0x1000);
    le_write(
        &mut bus,
        dma_reg(1, reg::CONTROL),
        (status::RUN << 16) | status::RUN,
    );
    // The channel waits while the drive is busy with the command.
    assert_eq!(bus.ram[0x8000..0x8004], [0; 4]);
    drive_done(&mut bus);
    assert_eq!(bus.ram[0x8000..0x8800], image[40 * 512..44 * 512]);
    // resCount 0 in both descriptors, xferStatus with RUN and ACTIVE.
    assert_eq!(bus.read32(0x1000 + 12).swap_bytes() & 0xFFFF, 0);
    assert_eq!(bus.read32(0x1010 + 12).swap_bytes() & 0xFFFF, 0);
    assert_eq!(
        (bus.read32(0x1010 + 12).swap_bytes() >> 16) & 0xFF00,
        status::RUN | status::ACTIVE
    );
    // The channel sits on the STOP; the status shows RUN without ACTIVE.
    assert_eq!(
        le_read(&mut bus, dma_reg(1, reg::STATUS)) & 0xFF00,
        status::RUN
    );
    assert_eq!(le_read(&mut bus, dma_reg(1, reg::COMMAND_PTR_LO)), 0x1020);
    // Both interrupts are latched: the drive's (14) and the descriptor's (3).
    let events = le_read(&mut bus, HEATHROW_BASE + 0x20);
    assert_eq!(
        events & (1 << irq::ATA1 | 1 << irq::ATA1_DMA),
        1 << irq::ATA1 | 1 << irq::ATA1_DMA
    );
    assert_eq!(bus.read8(ata_reg(1, 7)), 0x50, "the command is complete");
    // Cell 0's channel is a separate one.
    assert_eq!(le_read(&mut bus, dma_reg(0, reg::COMMAND_PTR_LO)), 0);

    // WRITE DMA: 1 sector to LBA 2, the channel started before the command.
    le_write(&mut bus, dma_reg(1, reg::CONTROL), status::RUN << 16);
    for i in 0..512u32 {
        bus.write8(0x9000 + i, (i * 3) as u8);
    }
    desc(&mut bus, 0x1100, cmd::OUTPUT_LAST << 12, 512, 0x9000);
    desc(&mut bus, 0x1110, cmd::STOP << 12, 0, 0);
    le_write(&mut bus, dma_reg(1, reg::COMMAND_PTR_LO), 0x1100);
    le_write(
        &mut bus,
        dma_reg(1, reg::CONTROL),
        (status::RUN << 16) | status::RUN,
    );
    assert_eq!(
        le_read(&mut bus, dma_reg(1, reg::STATUS)) & 0xFF00,
        status::RUN | status::ACTIVE,
        "waiting for the drive"
    );
    bus.write8(ata_reg(1, 2), 1);
    bus.write8(ata_reg(1, 3), 2);
    bus.write8(ata_reg(1, 7), 0xCA);
    drive_done(&mut bus);
    let drive = bus.ata[1].drives[0].as_ref().expect("drive");
    let img = drive.image.as_ref().expect("image");
    assert!((0..512).all(|i| img[2 * 512 + i] == (i * 3) as u8));
    assert!(drive.dirty);
    assert_eq!(bus.read8(ata_reg(1, 7)), 0x50);
}

/// One READ DMA moved by two DBDMA programs, the second started from the
/// first one's interrupt without RUN being cleared, as Mac OS X's driver
/// moves a transfer too long for its table: the second program's interrupt
/// is an edge of its own. The first one's pulse is still up when all events
/// are cleared at once (bit 31), and down when its own bit is written.
#[test]
fn a_second_dma_program_interrupts_again_within_the_first_ones_pulse() {
    second_dma_program(0x8000_0000, true);
    second_dma_program(1 << irq::ATA1_DMA, false);
}

fn second_dma_program(acknowledge: u32, still_up: bool) {
    use crate::dbdma::{cmd, reg, status};
    let mut bus = G3Bus::new(16);
    let image = disk(64);
    bus.attach_disk(1, 0, image.clone());
    let int_always = 3 << 4;
    let program = |bus: &mut G3Bus, at: u32, address: u32| {
        let words = [
            1024 | u32::from(cmd::INPUT_MORE) << 28,
            address,
            0,
            0,
            (u32::from(cmd::NOP << 12) | int_always) << 16,
            0,
            0,
            0,
            u32::from(cmd::STOP) << 28,
        ];
        for (i, w) in (0u32..).zip(words) {
            bus.write32(at + 4 * i, w.swap_bytes());
        }
    };
    program(&mut bus, 0x1000, 0x8000);
    program(&mut bus, 0x1100, 0x8400);
    let go = |bus: &mut G3Bus, at: u32| {
        le_write(bus, dma_reg(1, reg::COMMAND_PTR_LO), at);
        let run = status::RUN | status::WAKE;
        le_write(bus, dma_reg(1, reg::CONTROL), run << 16 | run);
    };
    let dma = 1 << irq::ATA1_DMA;
    let events = |bus: &mut G3Bus| le_read(bus, HEATHROW_BASE + 0x20);
    // READ DMA: 4 sectors from LBA 40.
    for (r, v) in [(6, 0xE0), (2, 4), (3, 40), (4, 0), (5, 0), (7, 0xC8)] {
        bus.write8(ata_reg(1, r), v);
    }
    go(&mut bus, 0x1000);
    drive_done(&mut bus);
    assert_eq!(events(&mut bus) & dma, dma);
    assert_eq!(bus.ram[0x8000..0x8400], image[40 * 512..42 * 512]);
    assert_eq!(bus.ram[0x8400..0x8800], [0; 1024]);
    // Acknowledged, and the rest sent for at once.
    le_write(&mut bus, HEATHROW_BASE + 0x28, acknowledge);
    assert_eq!(events(&mut bus) & dma, 0);
    let level = le_read(&mut bus, HEATHROW_BASE + 0x2C) & dma != 0;
    assert_eq!(level, still_up, "acknowledged with {acknowledge:08x}");
    assert_eq!(bus.ata_dma_line[1] > 0, still_up);
    go(&mut bus, 0x1100);
    drive_done(&mut bus);
    assert_eq!(bus.ram[0x8400..0x8800], image[42 * 512..44 * 512]);
    assert_eq!(events(&mut bus) & dma, dma, "the second one's interrupt");
}

/// An ATAPI drive on cell 1: its signature, IDENTIFY PACKET DEVICE and a
/// READ (10) packet through the bus.
#[test]
fn an_atapi_drive_reads_a_disc_through_the_bus() {
    let mut bus = G3Bus::new(16);
    let disc: Vec<u8> = (0..16 * 2048)
        .map(|i| (i / 2048) as u8 ^ (i as u8))
        .collect();
    bus.attach_cdrom(1, 0, Some(disc.clone()));
    assert_eq!(
        (bus.read8(ata_reg(1, 4)), bus.read8(ata_reg(1, 5))),
        (0x14, 0xEB),
        "the ATAPI signature"
    );
    bus.write8(ata_reg(1, 6), 0xA0);
    bus.write8(ata_reg(1, 7), 0xA1);
    assert_eq!(
        bus.read16(ata_reg(1, 0)),
        0xC085,
        "word 0 = $85C0, low byte first"
    );
    for _ in 0..255 {
        bus.read16(ata_reg(1, 0));
    }
    // PACKET with a 2048-byte limit, then READ (10) of block 5.
    bus.write8(ata_reg(1, 1), 0);
    bus.write8(ata_reg(1, 4), 0x00);
    bus.write8(ata_reg(1, 5), 0x08);
    bus.write8(ata_reg(1, 7), 0xA0);
    assert_eq!(bus.read8(ata_reg(1, 2)), 1, "command phase");
    for w in [[0x28u8, 0], [0, 0], [0, 5], [0, 0], [1, 0], [0, 0]] {
        bus.write16(ata_reg(1, 0), u16::from_be_bytes(w));
    }
    assert_eq!(bus.read8(ata_reg(1, 2)), 2, "data phase");
    let n = usize::from(bus.read8(ata_reg(1, 4))) | usize::from(bus.read8(ata_reg(1, 5))) << 8;
    assert_eq!(n, 2048);
    let data: Vec<u8> = (0..n).map(|_| bus.read8(ata_reg(1, 0))).collect();
    assert_eq!(data, disc[5 * 2048..6 * 2048]);
    assert_eq!(bus.read8(ata_reg(1, 2)), 3, "status phase");
    assert_eq!(bus.read8(ata_reg(1, 7)) & 0x89, 0);
    // An empty drive answers the signature too and reports no medium.
    let mut bus = G3Bus::new(16);
    bus.attach_cdrom(1, 0, None);
    assert_eq!(bus.read8(ata_reg(1, 5)), 0xEB);
}

/// NVRAM and PRAM survive as one image, and a Cuda reset request restarts
/// the processor without touching them.
/// A start-up disk chosen from outside goes into the extended PRAM at the
/// ROM's read of its record: again after the ROM set its defaults on a
/// blank PRAM, and once only when the PRAM is signed.
#[test]
fn the_start_up_record_is_put_in_when_the_rom_reads_it() {
    use crate::nvram::{startup_record_for_ata, startup_record_for_card, startup_record_for_scsi};
    use crate::nvram::{STARTUP_RECORD, XPRAM_SIGNATURE};
    assert_eq!(startup_record_for_ata(1), [1, 0, 0x20, 0]);
    assert_eq!(startup_record_for_scsi(2), [0x10, 1, 0, 0]);
    assert_eq!(startup_record_for_card("A1", 2), Some([0x10, 1, 0x0D, 0]));
    assert_eq!(startup_record_for_card("C1", 0), Some([0, 1, 0x0F, 0]));
    assert_eq!(startup_record_for_card("J12", 2), None);
    let mut b = G3Bus::new(16);
    let at = |i: usize| HEATHROW_BASE + 0x60000 + ((STARTUP_RECORD + i) as u32) * 16;
    let read = |b: &mut G3Bus| [0, 1, 2, 3].map(|i| b.read8(at(i)));
    assert_eq!(read(&mut b), [0; 4], "nothing chosen");
    b.startup_record = Some(startup_record_for_scsi(5));
    assert_eq!(read(&mut b), [0x28, 1, 0, 0]);
    // The PRAM was not signed: the ROM writes its defaults and reads again.
    b.nvram[XPRAM_SIGNATURE].copy_from_slice(b"NuMc");
    b.nvram[STARTUP_RECORD..STARTUP_RECORD + 4].copy_from_slice(&[0, 0, 0x66, 0x66]);
    assert_eq!(read(&mut b), [0x28, 1, 0, 0]);
    // What the Mac chooses afterwards stays.
    b.write8(at(0), 0x10);
    assert_eq!(read(&mut b), [0x10, 1, 0, 0]);
}

#[test]
fn nvram_and_pram_round_trip_and_survive_a_cuda_reset() {
    let mut m = BeigeG3::new(16);
    assert!(m.set_of_variables(&[("boot-device", "ide0/disk@0:3"), ("auto-boot?", "false")]));
    m.bus.cuda.pram[0x10] = 0xA8;
    m.bus.nvram[0x1234] = 0x5A;
    let image = m.nvram_image();
    assert_eq!(image.len(), 8192 + 256);
    // A new machine (the next session) gets it back.
    let mut next = BeigeG3::new(16);
    assert!(
        !next.load_nvram_image(&image[..100]),
        "a wrong size is refused"
    );
    assert!(next.load_nvram_image(&image));
    assert_eq!(next.bus.nvram[0x1234], 0x5A);
    assert_eq!(next.bus.cuda.pram[0x10], 0xA8);
    let vars = next.of_variables().expect("a valid Open Firmware block");
    assert_eq!(vars.get("boot-device").as_deref(), Some("ide0/disk@0:3"));
    assert_eq!(vars.get("auto-boot?").as_deref(), Some("false"));
    // NVRAM is also what the guest reads at Heathrow +0x60000 (a byte every 16).
    assert_eq!(next.bus.read8(HEATHROW_BASE + 0x60000 + 0x1234 * 16), 0x5A);
    // Cuda's RESET_SYSTEM: the processor goes back to the reset vector.
    next.cpu.pc = 0x1234;
    next.bus.cuda.reset_requested = true;
    next.run(1);
    assert_eq!(next.resets, 1);
    assert!(!next.bus.cuda.reset_requested);
    assert_eq!(next.bus.nvram[0x1234], 0x5A, "memory of the settings stays");
    assert_eq!(next.bus.cuda.pram[0x10], 0xA8);
}

/// A drive takes time over a command: its interrupt reaches Heathrow and
/// its DBDMA channel moves data only half a millisecond after the command
/// register was written (the Mac OS's virtual memory pager needs the code
/// that issued the command to be back in its wait first), and the next
/// block of a PIO transfer is announced a moment after the last was read.
#[test]
fn a_drive_takes_time_over_a_command_and_between_pio_blocks() {
    let mut bus = G3Bus::new(16);
    let image = disk(32);
    bus.attach_disk(0, 0, image.clone());
    le_write(&mut bus, HEATHROW_BASE + 0x24, 1 << irq::ATA0);
    let level = |bus: &mut G3Bus| le_read(bus, HEATHROW_BASE + 0x2C) & (1 << irq::ATA0) != 0;
    let cycles = |bus: &mut G3Bus, n: u32| {
        for _ in 0..n / 8 {
            let i = 8 * u64::from(bus.mips) * 1000 / 7_834 + 1;
            bus.advance(i as u32);
        }
    };
    // READ SECTORS, two sectors from LBA 3.
    bus.write8(ata_reg(0, 6), 0xE0);
    bus.write8(ata_reg(0, 2), 2);
    bus.write8(ata_reg(0, 3), 3);
    bus.write8(ata_reg(0, 4), 0);
    bus.write8(ata_reg(0, 5), 0);
    bus.write8(ata_reg(0, 7), 0x20);
    assert!(!level(&mut bus));
    cycles(&mut bus, ATA_COMMAND_CYCLES - 200);
    assert!(!level(&mut bus), "not before its time");
    assert!(!bus.irq_pending());
    cycles(&mut bus, 400);
    assert!(level(&mut bus), "half a millisecond after the command");
    assert!(bus.irq_pending());
    // The status read takes the interrupt back at once; the first sector.
    assert_eq!(bus.read8(ata_reg(0, 7)) & 0x08, 0x08);
    assert!(!level(&mut bus));
    for i in 0..256usize {
        let w = bus.read16(HEATHROW_BASE + ATA_BASE[0]);
        assert_eq!(
            w.to_be_bytes(),
            [image[3 * 512 + 2 * i], image[3 * 512 + 2 * i + 1]]
        );
    }
    // The second sector is ready a step later, not with the last word.
    assert!(!level(&mut bus), "the next block is not announced at once");
    assert_eq!(bus.ata_busy[0], ATA_STEP_CYCLES);
    cycles(&mut bus, ATA_STEP_CYCLES + 16);
    assert!(level(&mut bus));
    // A machine reset clears what was in flight.
    bus.write8(ata_reg(0, 7), 0x20);
    assert_ne!(bus.ata_busy[0], 0);
    let mut m = BeigeG3::new(1);
    m.bus = bus;
    m.reset();
    assert_eq!(m.bus.ata_busy, [0, 0]);
}

/// A card in a PCI slot answers configuration cycles at its device number
/// through Grackle, its window decodes once assigned, its interrupt reaches
/// the slot's Heathrow bit, and it (with the mouse plugged into it) is in a
/// saved state and survives a reset.
#[test]
fn a_usb_card_in_slot_b1_answers_interrupts_and_is_saved() {
    let mut m = with_program(&[B_SELF]);
    assert!(!m.insert_pci_card("D1", pci::Card::by_name("usb").unwrap()));
    assert!(m.insert_pci_card("B1", pci::Card::by_name("usb").unwrap()));
    // Configuration cycle to device 0x0E, register 0 (map B, byte-swapped).
    let cfg = |dev: u32, reg: u32| (0x8000_0000 | dev << 11 | reg).swap_bytes();
    m.bus.write32(GRACKLE_ADDR_B, cfg(0x0E, 0));
    assert_eq!(m.bus.read32(GRACKLE_DATA_B).swap_bytes(), 0xC861_1045);
    m.bus.write32(GRACKLE_ADDR_B, cfg(0x0E, 0x10));
    m.bus.write32(GRACKLE_DATA_B, 0x8180_0000u32.swap_bytes());
    assert_eq!(m.bus.read32(0x8180_0000), 0x1000_0000, "HcRevision");
    assert_eq!(m.bus.read16(0x8180_0000), 0x1000);
    assert_eq!(m.bus.read8(0x8180_0000), 0x10);
    // HcInterruptEnable: MIE and SF (stwbrx order), then the controller
    // operational: start-of-frame interrupts on Heathrow bit 24.
    m.bus.write32(0x8180_0010, 0x0400_0080);
    m.bus.write32(0x8180_0004, 0x8000_0000);
    m.pci_card("B1")
        .and_then(|c| c.ohci())
        .unwrap()
        .attach(0, hid::HidDevice::mouse());
    m.bus.advance(1_000_000);
    assert!(
        m.bus.irq_debug().contains("level=01000000"),
        "{}",
        m.bus.irq_debug()
    );
    // Saved and restored with the card, its window and the mouse.
    let state = m.save_state();
    let mut again = with_program(&[B_SELF]);
    again.load_state(&state).expect("the state loads");
    assert_eq!(again.bus.read32(0x8180_0000), 0x1000_0000);
    let ohci = again.pci_card("B1").and_then(|c| c.ohci()).unwrap();
    assert!(ohci.devices[0].is_some(), "the mouse");
    // A reset: the card's power-on state (no window), the mouse still in.
    again.reset();
    assert_eq!(again.bus.read32(0x8180_0000), 0xFFFF_FFFF);
    let ohci = again.pci_card("B1").and_then(|c| c.ohci()).unwrap();
    assert!(ohci.devices[0].is_some(), "the mouse");
}

/// A SCSI card with its expansion ROM and a disk: the ROM window answers
/// once the firmware enables it, and a saved state brings back the card,
/// its ROM and the disk's contents.
#[test]
fn a_scsi_card_with_its_rom_and_disk_is_saved() {
    let mut m = with_program(&[B_SELF]);
    let rom =
        mac_core::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0x12, 0x34], 0x800);
    let mut card = pci::Card::by_name("scsi-53c875").unwrap();
    card.scsi()
        .unwrap()
        .targets
        .attach_disk(2, vec![0x5A; 64 * 512]);
    assert!(m.insert_pci_card_with_rom("C1", card, Some(rom)));
    let cfg = |dev: u32, reg: u32| (0x8000_0000 | dev << 11 | reg).swap_bytes();
    m.bus.write32(GRACKLE_ADDR_B, cfg(0x0F, 0x30));
    m.bus.write32(GRACKLE_DATA_B, 0x9000_0001u32.swap_bytes());
    assert_eq!(m.bus.read16(0x9000_0000), 0x55AA);
    let state = m.save_state();
    let mut again = with_program(&[B_SELF]);
    again.load_state(&state).expect("the state loads");
    assert_eq!(again.bus.read8(0x9000_0049), 0x34, "the ROM came back");
    let scsi = again.pci_card("C1").and_then(|c| c.scsi()).unwrap();
    assert_eq!(scsi.targets.disk_at(2).map(|d| d[100]), Some(0x5A));
}

/// States are format 10 (`A`). A state of an older format is refused by
/// its header, with the reason, whatever cards it holds; the cards whose
/// memory a state carries come back from a current one.
#[test]
fn a_state_of_an_older_format_is_refused_by_its_header() {
    let mut m = with_program(&[B_SELF]);
    assert!(m.insert_pci_card("B1", pci::Card::by_name("usb").unwrap()));
    m.bus.ram[0x200] = 0x5C;
    let state = m.save_state();
    assert_eq!(&state[..8], b"G3BEIGEC");
    let before = m.save_state();
    for (byte, name) in [(b'9', "9"), (b'A', "10"), (b'B', "11")] {
        let mut old = state.clone();
        old[7] = byte;
        let e = m.load_state(&old).expect_err("refused");
        assert!(e.contains("another version"), "{e}");
        assert!(e.contains(&format!("state format {name}")), "{e}");
        assert!(e.contains("reads format 12"), "{e}");
        // The header alone is enough: nothing after it is read.
        let e = m.load_state(&old[..8]).expect_err("refused");
        assert!(e.contains(&format!("state format {name}")), "{e}");
    }
    assert!(m.save_state() == before, "a refused state changes nothing");

    for name in ["voodoo2", "voodoo4", "voodoo5", "rage128-pci"] {
        let mut m = with_program(&[B_SELF]);
        assert!(m.insert_pci_card("C1", pci::Card::by_name(name).unwrap()));
        if let Some(pci::Card::Vsa(c)) = m.pci_card("C1") {
            c.mem[0x30_0000] = 0x6D;
        }
        let state = m.save_state();
        let mut again = with_program(&[B_SELF]);
        assert!(again.insert_pci_card("C1", pci::Card::by_name(name).unwrap()));
        again.load_state(&state).expect("its format loads");
        if let Some(pci::Card::Vsa(c)) = again.pci_card("C1") {
            assert_eq!(c.mem[0x30_0000], 0x6D, "{name}: the card's memory");
        }
        assert!(again.save_state() == state, "{name}");
    }
}

/// The Anubus display in a slot comes back from a state with its desktop
/// (mode, palette, memory, the driver's state) and with its 3D engine as
/// it was drawing: registers, buffers, the picture on the monitor.
#[test]
fn a_state_brings_back_the_anubus_display_and_its_3d_engine() {
    use mac_devices::anubus_gfx::{AnubusGfx, Mode, PixelFormat};
    use mac_devices::pci::{Card, PciCard};
    use mac_devices::voodoo2::reg;
    fn card(m: &mut BeigeG3) -> &mut AnubusGfx {
        match m.pci_card("B1") {
            Some(Card::Anubus(c)) => c,
            _ => panic!("the card"),
        }
    }
    fn with_3d() -> BeigeG3 {
        let mut m = with_program(&[B_SELF]);
        let mut c = Card::by_name("anubus-gfx").unwrap();
        let Card::Anubus(a) = &mut c else {
            panic!("the card");
        };
        a.set_3d(true);
        assert!(m.insert_pci_card("B1", c));
        m
    }
    let w = |m: &mut BeigeG3, i: usize, v: u32| {
        card(m).write(8, (i * 4) as u32, v, !0, &mut []);
    };
    let mode = Mode {
        width: 1920,
        height: 1080,
        format: PixelFormat::Xrgb8888,
    };
    let mut m = with_3d();
    let c = card(&mut m);
    // The desktop.
    assert!(c.set_mode(mode));
    c.set_enabled(true);
    c.set_palette(7, 0x12_3456);
    c.vram[0x70_0000] = 0xA7;
    c.driver.open = true;
    // The engine: a green screen, shown.
    c.function_mut(1).expect("the 3D function").write(0x40, 1);
    w(&mut m, reg::FBI_INIT0, 1);
    w(&mut m, reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
    w(&mut m, reg::CLIP_LEFT_RIGHT, 640);
    w(&mut m, reg::CLIP_LOWY_HIGHY, 480);
    w(&mut m, reg::COLOR1, 0x0000_FF00);
    w(&mut m, reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
    w(&mut m, reg::FASTFILL_CMD, 0);
    w(&mut m, reg::SWAPBUFFER_CMD, 1);
    let mut shown = Vec::new();
    let slots = |m: &BeigeG3, out: &mut Vec<u32>| m.bus.slots.passthrough(out);
    assert_eq!(slots(&m, &mut shown), Some((640, 480)));
    assert_eq!(shown[640 * 240 + 320], 0x00_FF00);

    m.sync_rasterisers();
    let state = m.save_state();
    w(&mut m, reg::FBI_INIT0, 0);
    let c = card(&mut m);
    c.vram[0x70_0000] = 0;
    c.set_enabled(false);
    c.driver = Default::default();
    assert_eq!(slots(&m, &mut Vec::new()), None);

    let mut other = with_3d();
    for m in [&mut m, &mut other] {
        m.load_state(&state).expect("the state loads");
        let mut back = Vec::new();
        assert_eq!(slots(m, &mut back), Some((640, 480)));
        assert!(back == shown, "the engine's picture as it was saved");
        let c = card(m);
        assert_eq!((c.mode(), c.enabled()), (mode, true));
        assert_eq!(c.palette(7), 0x12_3456);
        assert_eq!(c.vram[0x70_0000], 0xA7);
        assert!(c.driver.open);
        let e = c.engine().expect("the engine");
        assert_eq!((e.fills, e.swaps), (1, 1));
        assert!(m.save_state() == state, "the same bytes again");
    }
}

/// The devices are brought up to date every 15 device cycles or so only
/// while one of them is in a timed exchange (a Cuda packet, a drive busy
/// with a command, a byte typed on the serial line); every 80 the rest of
/// the time.
#[test]
fn the_devices_are_stepped_finely_only_during_a_timed_exchange() {
    let mut m = with_program(&[B_SELF]);
    m.set_mips(100);
    assert!(!m.bus.timing_busy(), "a new machine is idle");
    assert_eq!(m.slice(), 1000, "idle: 80 cycles at 100 MIPS");
    // A drive takes time over a command.
    m.bus.ata_busy[0] = 100;
    assert_eq!(m.slice(), 200, "15 cycles");
    m.bus.advance(100 * 13);
    assert_eq!(m.bus.ata_busy[0], 0);
    assert_eq!(m.slice(), 1000);
    // A key with autopoll on: Cuda's packet waits for the Mac (TREQ).
    m.bus.cuda.autopoll = true;
    m.key_event(0x00, true);
    assert_eq!(m.slice(), 1000, "Cuda has not looked yet");
    m.bus.advance(13);
    assert!(m.bus.cuda.busy());
    assert_eq!(m.slice(), 200);
    // The same choice after a state is loaded.
    let state = m.save_state();
    let mut again = with_program(&[B_SELF]);
    again.load_state(&state).expect("the state loads");
    assert_eq!(again.slice(), 200);
    // A byte typed on the serial line.
    let mut m = with_program(&[B_SELF]);
    m.set_mips(100);
    m.bus.serial_in.push_back(b'a');
    assert_eq!(m.slice(), 200);
    m.bus.serial_in.clear();
    // The long step follows the instruction rate, within its bounds; the
    // short one is what it was.
    m.set_mips(300);
    assert_eq!(m.slice(), 3000);
    m.set_mips(1000);
    assert_eq!(m.slice(), 4096);
    m.bus.ata_busy[1] = 1;
    assert_eq!(m.slice(), 512);
}

/// A slot card's window is remembered from one access to the next, and
/// forgotten when a configuration register is written: the card answers
/// where its base address register says, not where it was. A window that
/// shares addresses with the video chip is never remembered.
#[test]
fn a_slot_cards_window_is_remembered_until_a_configuration_write() {
    let mut m = with_program(&[B_SELF]);
    assert!(m.insert_pci_card("B1", pci::Card::by_name("usb").unwrap()));
    let b = &mut m.bus;
    let dev = 0x0E;
    pci_write(b, dev, 0x10, 0x8180_0000);
    assert!(b.slot_window.is_none());
    // HcRevision, then HcHCCA written and read back, at the window.
    assert_eq!(b.read32(0x8180_0000), 0x1000_0000);
    let w = b.slot_window.expect("remembered");
    assert!(w.holds(0x8180_0018, 4) && !w.holds(0x8180_1000, 1));
    b.write32(0x8180_0018, 0x0000_8000u32.swap_bytes());
    assert_eq!(b.read32(0x8180_0018).swap_bytes(), 0x8000);
    assert_eq!(b.read16(0x8180_0018), 0x0080);
    assert_eq!(b.read8(0x8180_0019), 0x80);
    assert_eq!(b.slot_window, Some(w));
    // A built-in device's address in between leaves it.
    b.read32(HEATHROW_BASE + 0x20);
    assert_eq!(b.slot_window, Some(w));
    // The register moves: the old address is no card's, the new one is
    // this card's, with what was written.
    pci_write(b, dev, 0x10, 0x8190_0000);
    assert!(
        b.slot_window.is_none(),
        "dropped by the configuration write"
    );
    b.write32(0x8180_0018, 0x0001_0000u32.swap_bytes());
    assert!(b.slot_window.is_none());
    assert_eq!(b.read32(0x8190_0018).swap_bytes(), 0x8000);
    b.write32(0x8190_0018, 0x0002_0000u32.swap_bytes());
    assert_eq!(b.read32(0x8190_0018).swap_bytes(), 0x2_0000);
    // A store that would run past the window's end is looked up afresh.
    let w = b.slot_window.expect("remembered");
    assert!(w.holds(0x8190_0FFC, 4) && !w.holds(0x8190_0FFE, 4));
    // A byte write into a configuration register drops it too (map A's
    // data window, one lane).
    b.write32(
        GRACKLE_ADDR_A,
        (0x8000_0000u32 | dev << 11 | 0x10).swap_bytes(),
    );
    b.write8(GRACKLE_DATA_A + 3, 0x81);
    assert!(b.slot_window.is_none());
    // Inside the video chip's frame-buffer window: the card still answers
    // as before (the slots are asked first for a word), but the window is
    // looked up every time.
    pci_write(b, ATI_DEV, 0x10, 0x8200_0000);
    pci_write(b, ATI_DEV, 0x04, 0x0003);
    pci_write(b, dev, 0x10, 0x8210_0000);
    assert_eq!(b.read32(0x8210_0000), 0x1000_0000);
    assert!(b.slot_window.is_none(), "shared with the video chip");
    // Each run starts without it (cards change between runs).
    pci_write(b, dev, 0x10, 0x8180_0000);
    b.read32(0x8180_0000);
    assert!(b.slot_window.is_some());
    m.run(1);
    assert!(m.bus.slot_window.is_none());
}

/// An external interrupt the guest has acknowledged is not taken again on
/// the strength of the line as it was at the last device update.
#[test]
fn the_interrupt_line_is_asked_of_heathrow_when_the_interrupt_is_taken() {
    for jit in [false, true] {
        let mut m = with_program(&[B_SELF]);
        m.cpu.use_jit = jit;
        let bit = (1u32 << irq::SCC_A).swap_bytes();
        m.bus.write32(HEATHROW_BASE + 0x24, bit);
        m.bus.set_irq(irq::SCC_A, true);
        assert!(m.bus.external_interrupt());
        // The line as the last update saw it; then the event is
        // acknowledged (the handler's store) before interrupts are on.
        m.cpu.ext_irq = true;
        m.bus.write32(HEATHROW_BASE + 0x28, bit);
        assert!(!m.bus.external_interrupt());
        m.cpu.msr |= ppc_core::msr::EE;
        m.cpu.run(&mut m.bus, 4);
        assert_eq!(m.cpu.pc & 0xFFFF, 0x0100, "jit {jit}: not taken");
        assert!(!m.cpu.ext_irq);
        // A new edge is taken.
        m.bus.set_irq(irq::SCC_A, false);
        m.bus.set_irq(irq::SCC_A, true);
        m.cpu.ext_irq = true;
        m.cpu.run(&mut m.bus, 1);
        assert_eq!(m.cpu.pc, 0xFFF0_0500, "jit {jit}");
    }
}

/// A card's interrupt line reaches Heathrow at each access to the card,
/// not only at a device update: a line that drops and rises again between
/// two updates makes a new event.
#[test]
fn a_cards_interrupt_line_is_sampled_at_each_access_to_the_card() {
    let mut m = with_program(&[B_SELF]);
    assert!(m.insert_pci_card("B1", pci::Card::by_name("usb").unwrap()));
    pci_write(&mut m.bus, 0x0E, 0x10, 0x8180_0000);
    // HcInterruptEnable: MIE and RHSC (stwbrx order); a mouse plugged in
    // is a root hub status change.
    m.bus.write32(0x8180_0010, 0x8000_0040u32.swap_bytes());
    m.pci_card("B1")
        .and_then(|c| c.ohci())
        .unwrap()
        .attach(0, hid::HidDevice::mouse());
    let bit = 1u32 << 24;
    let event = |b: &mut G3Bus| b.read32(HEATHROW_BASE + 0x20).swap_bytes() & bit;
    assert_eq!(event(&mut m.bus), 0, "nothing has looked at the card yet");
    m.bus.read32(0x8180_000C);
    assert_eq!(event(&mut m.bus), bit, "seen at the access");
    // Acknowledged at Heathrow with the line still up: no new event.
    m.bus.write32(HEATHROW_BASE + 0x28, bit.swap_bytes());
    m.bus.read32(0x8180_000C);
    assert_eq!(event(&mut m.bus), 0);
    // The line down (HcInterruptDisable: MIE) and up again, with no
    // device update between: a new edge.
    m.bus.write32(0x8180_0014, 0x8000_0000u32.swap_bytes());
    assert_eq!(event(&mut m.bus), 0);
    m.bus.write32(0x8180_0010, 0x8000_0000u32.swap_bytes());
    assert_eq!(event(&mut m.bus), bit, "the second edge");
}

// ---- The Blue and White G3 (Board::Yosemite) --------------------------------

/// A configuration register of (bus, device) through map B.
fn cfg_addr(bus: u32, dev: u32, reg: u32) -> u32 {
    (0x8000_0000u32 | bus << 16 | dev << 11 | reg).swap_bytes()
}

fn cfg_read(b: &mut G3Bus, bus: u32, dev: u32, reg: u32) -> u32 {
    b.write32(GRACKLE_ADDR_B, cfg_addr(bus, dev, reg));
    b.read32(GRACKLE_DATA_B).swap_bytes()
}

fn cfg_write(b: &mut G3Bus, bus: u32, dev: u32, reg: u32, v: u32) {
    b.write32(GRACKLE_ADDR_B, cfg_addr(bus, dev, reg));
    b.write32(GRACKLE_DATA_B, v.swap_bytes());
}

#[test]
fn the_blue_and_white_board_has_paddington_and_usb_behind_the_21154() {
    let mut m = BeigeG3::blue_and_white(64);
    assert!(m.cpu.thermal_750, "the Mac OS calibrates the thermal unit");
    assert!(m.bus.ati.is_none(), "the display is a card");
    let b = &mut m.bus;
    assert_eq!(cfg_read(b, 0, 0, 0), 0x0002_1057, "the MPC106");
    assert_eq!(cfg_read(b, 0, yosemite::BRIDGE_DEV, 0), 0x0026_1011);
    assert_eq!(
        cfg_read(b, 0, 16, 0),
        0xFFFF_FFFF,
        "Heathrow's place is empty"
    );
    // Nothing answers on bus 1 until the bridge has its bus numbers.
    assert_eq!(cfg_read(b, 1, yosemite::MAC_IO_DEV, 0), 0xFFFF_FFFF);
    cfg_write(b, 0, yosemite::BRIDGE_DEV, 0x18, 0x0001_0100);
    assert_eq!(
        cfg_read(b, 1, yosemite::MAC_IO_DEV, 0),
        0x0017_106B,
        "Paddington"
    );
    assert_eq!(
        cfg_read(b, 1, yosemite::USB.dev.into(), 0),
        0xC861_1045,
        "USB"
    );
    assert_eq!(cfg_read(b, 2, yosemite::MAC_IO_DEV, 0), 0xFFFF_FFFF);
}

/// The Ultra ATA controller is on the Blue and White board, device 1
/// behind the bridge: its task file answers in PCI I/O space where its
/// base address registers put it, the data register 16 bits wide, its
/// interrupt is input 26, and the pending bit in its configuration space
/// clears with a 1. The Beige board has none.
#[test]
fn the_blue_and_white_board_has_a_cmd646_with_its_disk() {
    let mut m = BeigeG3::blue_and_white(64);
    let mut image = vec![0u8; 64 * 512];
    image[512 * 3..512 * 4].fill(0x5A);
    assert!(m.bus.attach_drive(
        crate::ULTRA_ATA_CELL,
        0,
        mac_devices::ata::Drive::disk(image)
    ));
    assert!(m.bus.ata[0].drives[0].is_none(), "not on Paddington's cell");
    assert!(m
        .bus
        .ata_bus(crate::ULTRA_ATA_CELL)
        .is_some_and(|c| c.drives[0].is_some()));
    let b = &mut m.bus;
    cfg_write(b, 0, yosemite::BRIDGE_DEV, 0x18, 0x0001_0100);
    let dev = u32::from(yosemite::ULTRA_ATA.dev);
    assert_eq!(cfg_read(b, 1, dev, 0), 0x0646_1095);
    assert_eq!(cfg_read(b, 0, dev, 0), 0xFFFF_FFFF, "not on bus 0");
    cfg_write(b, 1, dev, 0x10, 0x1090);
    cfg_write(b, 1, dev, 0x14, 0x1080);
    cfg_write(b, 1, dev, 0x04, 1);
    let (task, control) = (crate::PCI_IO_BASE + 0x1090, crate::PCI_IO_BASE + 0x1082);
    // READ SECTORS, sector 3.
    for (r, v) in [(6, 0xE0), (2, 1), (3, 3), (4, 0), (5, 0), (7, 0x20)] {
        b.write8(task + r, v);
    }
    let bit = 1u32 << yosemite::ULTRA_ATA.irq;
    b.write32(HEATHROW_BASE + 0x24, bit.swap_bytes());
    assert!(!b.irq_pending(), "the drive takes its time");
    // (About 34 instructions to a device cycle; the drive takes 3,917.)
    b.advance(2000);
    assert!(!b.irq_pending(), "not yet");
    for _ in 0..200 {
        b.advance(2000);
    }
    assert!(b.irq_pending(), "input 26");
    assert_eq!(cfg_read(b, 1, dev, 0x50) & 4, 4, "pending in CFR");
    assert_eq!(b.read8(control) & 0x08, 0x08, "DRQ in the alternate status");
    assert_eq!(b.read8(task + 7) & 0x08, 0x08);
    assert_eq!(b.read16(task), 0x5A5A, "the data register, 16 bits wide");
    for _ in 1..256 {
        b.read16(task);
    }
    assert_eq!(b.read8(control) & 0x08, 0, "the sector is read");
    cfg_write(b, 1, dev, 0x50, 4);
    assert_eq!(cfg_read(b, 1, dev, 0x50) & 4, 0, "cleared with a 1");

    let mut beige = BeigeG3::new(64);
    assert!(!beige.bus.attach_drive(
        crate::ULTRA_ATA_CELL,
        0,
        mac_devices::ata::Drive::disk(vec![0; 512])
    ));
    assert!(beige.bus.ata_bus(crate::ULTRA_ATA_CELL).is_none());
}

#[test]
fn the_io_cells_follow_paddingtons_base_address_register() {
    let mut m = BeigeG3::blue_and_white(64);
    let b = &mut m.bus;
    cfg_write(b, 0, yosemite::BRIDGE_DEV, 0x18, 0x0001_0100);
    // The boot block's place, then Open Firmware's.
    b.write8(HEATHROW_BASE + 0x60000 + 16 * 5, 0xA5);
    let dev = yosemite::MAC_IO_DEV;
    cfg_write(b, 1, dev, 0x04, 0); // memory space off while it moves
    cfg_write(b, 1, dev, 0x10, 0x8080_0000);
    assert_eq!(b.mio_base, HEATHROW_BASE, "not before memory space is on");
    cfg_write(b, 1, dev, 0x04, 2);
    assert_eq!(b.mio_base, 0x8080_0000);
    assert_eq!(b.read8(0x8080_0000 + 0x60000 + 16 * 5), 0xA5, "NVRAM");
    b.write8(0x8080_0000 + 0x16000 + 0x400, 0x38);
    assert_eq!(b.read8(0x8080_0000 + 0x16000 + 0x400), 0x38, "the VIA");
    b.write32(0x8080_0000 + 0x24, (1u32 << irq::VIA).swap_bytes());
    assert_eq!(b.read32(0x8080_0000 + 0x24).swap_bytes(), 1 << irq::VIA);
    // A size probe does not move them.
    cfg_write(b, 1, dev, 0x10, 0xFFFF_FFFF);
    cfg_write(b, 1, dev, 0x10, 0x8080_0000);
    assert_eq!(b.mio_base, 0x8080_0000);
    // The Beige G3's Heathrow stays where it is.
    let mut beige = BeigeG3::new(8);
    cfg_write(&mut beige.bus, 0, HEATHROW_DEV, 0x10, 0x8080_0000);
    assert_eq!(beige.bus.mio_base, HEATHROW_BASE);
}

#[test]
fn the_blue_and_white_slots_are_on_both_buses() {
    let mut m = BeigeG3::blue_and_white(64);
    assert!(
        !m.insert_pci_card("A1", Card::by_name("usb").unwrap()),
        "a Beige G3 slot"
    );
    assert!(m.insert_pci_card("J12", Card::by_name("usb").unwrap()));
    assert!(m.insert_pci_card("J10", Card::by_name("scsi-53c875").unwrap()));
    let b = &mut m.bus;
    cfg_write(b, 0, yosemite::BRIDGE_DEV, 0x18, 0x0001_0100);
    assert_eq!(
        cfg_read(b, 0, 16, 0),
        0xC861_1045,
        "J12 is device 16 on bus 0"
    );
    assert_eq!(cfg_read(b, 1, 16, 0), 0xFFFF_FFFF);
    assert_eq!(
        cfg_read(b, 1, 3, 0) & 0xFFFF,
        0x1000,
        "J10 is device 3 behind the bridge"
    );
    assert_eq!(cfg_read(b, 0, 3, 0), 0xFFFF_FFFF);
    assert_eq!(cfg_read(b, 1, 2, 0), 0xFFFF_FFFF, "J11 is empty");
    assert_eq!(pci_slots(Board::Yosemite).len(), 4);
    assert_eq!(pci_slots(Board::Gossamer)[0].name, "A1");
}

/// Interrupt 22 is the built-in video chip's on the Beige board and slot
/// J12's on the Blue and White. A card there that holds its line (the
/// Rage 128's vertical blank before the Mac OS has a handler for it: the
/// nanokernel acknowledges the event and returns) must not make a new
/// event at every device update.
#[test]
fn a_card_holding_the_66_mhz_slots_line_interrupts_once() {
    let mut m = BeigeG3::blue_and_white(64);
    assert!(m.insert_pci_card("J12", Card::by_name("rage128-pci").unwrap()));
    let Some(Card::Rage128(card)) = m.pci_card("J12") else {
        panic!("the card in J12");
    };
    card.chip
        .write(mac_devices::rage128::reg::GEN_INT_CNTL, 1, !0);
    card.chip.vblank();
    let b = &mut m.bus;
    let bit = 1u32 << 22;
    b.write32(HEATHROW_BASE + 0x24, bit.swap_bytes());
    b.advance(100);
    assert!(b.irq_pending(), "the card's line reaches input 22");
    b.write32(HEATHROW_BASE + 0x28, 0x8000_0000u32.swap_bytes());
    b.advance(100);
    b.advance(100);
    assert_eq!(
        b.read32(HEATHROW_BASE + 0x2C).swap_bytes() & bit,
        bit,
        "still asserted"
    );
    assert!(!b.irq_pending(), "no new edge while the line is held");
}

/// The disks on the Blue and White's Ultra ATA controller come back with a
/// state: one held in memory as it was when the state was saved, and one
/// in a sparse image file still joined to its file.
#[test]
fn a_blue_and_white_state_keeps_the_ultra_ata_disks() {
    use mac_core::sparse::SparseImage;
    let dir = mac_core::fixtures::ScratchDir::new("g3-ultra-ata-state");
    let path = dir.join("hd.hda");
    let mut file = SparseImage::create(&path, 4 << 20).expect("a sparse image");
    file.write_at(5 * 512, &[0x5A; 512]).expect("written");
    drop(file);
    let build = || {
        let mut m = BeigeG3::blue_and_white(64);
        m.bus.attach_disk(2, 0, disk(32));
        let file = SparseImage::open(&path).expect("the image opens");
        m.bus.attach_sparse_disk(2, 1, file);
        m
    };
    let mut m = build();
    let image = |m: &mut BeigeG3| {
        let c = m.bus.ultra_ata().expect("the controller");
        let d = c.channels[0].drives[0].as_mut().expect("the master");
        d.image.take().expect("its image")
    };
    let mut changed = image(&mut m);
    changed[700] ^= 0xFF;
    m.bus.attach_disk(2, 0, changed.clone());
    let state = m.save_state();
    drop(m);
    let mut again = build();
    again.load_state(&state).expect("the state loads");
    assert!(image(&mut again) == changed, "the disk in memory");
    let c = again.bus.ultra_ata().expect("the controller");
    let slave = c.channels[0].drives[1].as_mut().expect("the slave");
    let file = slave.sparse.0.as_mut().expect("its file");
    let mut sector = [0u8; 512];
    file.read_at(5 * 512, &mut sector).expect("read");
    assert_eq!(sector, [0x5A; 512]);
}

/// A Blue and White's state brings the board back (the bridge, where
/// the I/O chip is, the thermal unit the Mac OS polls), and is not taken
/// by a Beige G3 (the ROMs differ; without one the board decides).
#[test]
fn a_blue_and_white_state_loads_into_a_blue_and_white_only() {
    let mut m = BeigeG3::blue_and_white(64);
    cfg_write(&mut m.bus, 0, yosemite::BRIDGE_DEV, 0x18, 0x0001_0100);
    m.bus.ram[0x300] = 0xA7;
    let state = m.save_state();
    let mut other = BeigeG3::blue_and_white(64);
    other.load_state(&state).expect("its own state loads");
    assert_eq!(other.bus.board, Board::Yosemite);
    assert!(other.cpu.thermal_750);
    assert_eq!(other.bus.ram[0x300], 0xA7);
    assert!(other.save_state() == state);
    assert_eq!(
        cfg_read(&mut other.bus, 1, yosemite::MAC_IO_DEV, 0),
        0x0017_106B
    );
    let mut beige = BeigeG3::new(64);
    let e = beige.load_state(&state).expect_err("another board's state");
    assert!(e.contains("other Power Macintosh G3 board"), "{e}");
    assert_eq!(beige.bus.board, Board::Gossamer);
}

#[test]
fn the_blue_and_white_keeps_its_variables_in_chrp_partitions() {
    let mut m = BeigeG3::blue_and_white(64);
    assert!(m.set_of_variables(&[("auto-boot?", "false"), ("boot-device", "cd:,\\:tbxi")]));
    assert_eq!(
        nvram_chrp::variables(&m.bus.nvram),
        [
            ("auto-boot?".to_string(), "false".to_string()),
            ("boot-device".to_string(), "cd:,\\:tbxi".to_string())
        ]
    );
    assert!(
        nvram::OfConfig::read(&m.bus.nvram).is_none(),
        "no Old World block"
    );
}

/// The Blue and White G3's time base runs at 14 MHz of guest time whatever
/// the instruction rate, and never ticks more often than every ninth
/// instruction, so the slowest rate is 126 MIPS: the Mac OS X kernel
/// counts it over 11.25 million instructions and its arithmetic overflows
/// past 1.4 million ticks, and Mac OS 9's time runs slow with a time base
/// under sixteen VIA clocks (12.5 MHz). The Beige G3 keeps 50 MHz.
#[test]
fn the_blue_and_white_time_base_is_slow_enough_for_the_mac_os_x_kernel() {
    let mut m = BeigeG3::blue_and_white(64);
    assert_eq!(m.bus.board.time_base_mhz(), 14);
    assert_eq!((m.bus.mips, m.cpu.tb_div), (266, 19));
    // The kernel's loop, and the largest count it can multiply by
    // 0xBF401675E5D in 64 bits.
    const LOOP: u64 = 11_250_000;
    const MOST: u64 = u64::MAX / 0xBF4_0167_5E5D;
    // Mac OS 9's Time Manager: sixteen VIA clocks over the time base's
    // rate must be less than one.
    const VIA_16: u32 = 16 * 783_360;
    for (ask, mips) in [(100, 126), (149, 140), (250, 238), (266, 266), (5, 126)] {
        assert_eq!(m.set_mips(ask), mips);
        assert_eq!(m.bus.mips / m.cpu.tb_div, 14, "14 MHz at {mips} MIPS");
        assert!(m.bus.mips * 1_000_000 / m.cpu.tb_div > VIA_16);
        let ticks = LOOP / u64::from(m.cpu.tb_div);
        assert!(ticks <= MOST, "{ticks} ticks at {mips} MIPS");
    }
    // A reset keeps the ratio.
    m.set_mips(100);
    m.reset();
    assert_eq!(m.cpu.tb_div, 9);

    let mut beige = BeigeG3::new(64);
    assert_eq!((beige.bus.mips, beige.cpu.tb_div), (266, 2));
    assert_eq!(beige.set_mips(149), 100);
    assert_eq!(beige.cpu.tb_div, 2);
}

/// The Power Mac G4 (PCI Graphics) is the Blue and White's board with a
/// 7400, which a reset keeps. Its ROM is installed with the firmware's
/// processor test widened when the image has one, and `nvramrc` names the
/// machine, once, beside what the script already holds. Its states and a
/// Blue and White's do not load into each other.
#[test]
fn the_power_mac_g4_pci_is_the_blue_and_white_board_with_a_7400() {
    use mac_core::fw_update::{adler32, lift_g4_block, YOSEMITE_IMAGES};
    let mut m = BeigeG3::power_mac_g4_pci(64);
    assert!(m.is_g4() && !BeigeG3::blue_and_white(64).is_g4());
    assert_eq!(m.bus.board, Board::Yosemite);
    assert_eq!(m.cpu.model.pvr() >> 16, 0x000C);
    assert!(m.bus.ultra_ata().is_some());
    m.reset();
    assert!(m.is_g4(), "a reset keeps the processor");

    // An image with the 750-only test in both Open Firmware copies.
    let mut rom = vec![0u8; yosemite::ROM_SIZE];
    for (start, sum) in YOSEMITE_IMAGES {
        rom[start + 0x3610..][..4].copy_from_slice(&[0x70, 0x21, 0x01, 0x00]);
        let a = adler32(1, &rom[start..sum]);
        rom[sum..sum + 4].copy_from_slice(&a.to_be_bytes());
    }
    assert!(m.load_g4_rom(&rom));
    let top = ROM_SIZE - yosemite::ROM_SIZE;
    let mut lifted = rom.clone();
    assert!(lift_g4_block(&mut lifted));
    assert!(m.bus.rom[top..] == lifted[..], "the test widened");
    let script = |m: &BeigeG3| {
        nvram_chrp::variables(&m.bus.nvram)
            .into_iter()
            .find(|(k, _)| k == "nvramrc")
            .map(|(_, v)| v)
    };
    assert_eq!(script(&m).as_deref(), Some(yosemite::G4_NVRAMRC));
    // Again, and beside a line of the user's: once, first.
    assert!(m.set_of_variables(&[("boot-device", yosemite::BOOT_ULTRA)]));
    assert!(m.name_as_g4());
    assert_eq!(script(&m).as_deref(), Some(yosemite::G4_NVRAMRC));
    let mut own = BeigeG3::power_mac_g4_pci(64);
    assert!(own.set_of_variables(&[("nvramrc", ": hi .\" hi\" ;")]));
    assert!(own.name_as_g4());
    let both = format!(
        "{}
: hi .\" hi\" ;",
        yosemite::G4_NVRAMRC
    );
    assert_eq!(script(&own).as_deref(), Some(both.as_str()));
    // The line of an earlier version, kept in a profile's NVRAM, goes.
    let old = format!("{}2dup ...", yosemite::G4_NVRAMRC_START);
    assert!(own.set_of_variables(&[("nvramrc", &format!("{old}\n: hi .\" hi\" ;"))]));
    assert!(own.name_as_g4());
    assert_eq!(script(&own).as_deref(), Some(both.as_str()));
    let vars = nvram_chrp::variables(&own.bus.nvram);
    assert!(vars.iter().any(|(k, v)| k == "use-nvramrc?" && v == "true"));
    // An image without the test (a G4's own ROM): as it is, NVRAM too.
    let mut plain = BeigeG3::power_mac_g4_pci(64);
    assert!(plain.load_g4_rom(&vec![0x60u8; yosemite::ROM_SIZE]));
    assert!(plain.bus.rom[top..].iter().all(|&b| b == 0x60));
    assert_eq!(script(&plain), None);

    // States: tied to the processor (and to the ROM, which differs).
    let g4 = BeigeG3::power_mac_g4_pci(64);
    let state = g4.save_state();
    let mut again = BeigeG3::power_mac_g4_pci(64);
    again.load_state(&state).expect("its own state loads");
    assert!(again.is_g4());
    let mut g3 = BeigeG3::blue_and_white(64);
    let e = g3.load_state(&state).expect_err("a G4's state in a G3");
    assert!(e.contains("another processor"), "{e}");
    let e = again
        .load_state(&BeigeG3::blue_and_white(64).save_state())
        .expect_err("a G3's state in a G4");
    assert!(e.contains("another processor"), "{e}");
}

/// The Blue and White G3's Ethernet cell says it is Paddington's (Open
/// Firmware names it "bmac+" by that), the Beige's as before, at each width.
#[test]
fn each_boards_ethernet_cell_has_its_own_chip_id() {
    for (board, want) in [
        (Board::Gossamer, 1),
        (Board::Yosemite, bmac::CHIPID_PADDINGTON),
    ] {
        let mut m = BeigeG3::for_board(board, 32);
        let at = m.bus.mio_base + 0x1_1000 + bmac::reg::CHIPID;
        assert_eq!(m.bus.read32(at).swap_bytes(), want, "{board:?}");
        assert_eq!(m.bus.read16(at).swap_bytes(), want as u16, "{board:?}");
    }
}

/// Bit 31 written to bank 0's clear register drops both banks' events: the
/// nanokernel Mac OS 9.2.2 brings writes it there only, and the event of a
/// pulse in bank 1 that was already over came for ever. Written to bank 1's
/// it leaves bank 0's, which the Beige's ROM has read by then.
#[test]
fn clearing_every_event_of_bank_0_reaches_bank_1_but_not_back() {
    let mut m = BeigeG3::new(32);
    let base = m.bus.mio_base;
    m.bus.write32(base + 0x14, 0x0000_0003u32.swap_bytes());
    m.bus.set_irq(irq::BMAC_TX_DMA, true);
    m.bus.set_irq(irq::BMAC_TX_DMA, false);
    assert!(m.bus.irq_pending());
    m.bus.write32(base + 0x28, 0x8000_0000u32.swap_bytes());
    assert!(!m.bus.irq_pending(), "{}", m.bus.irq_debug());

    m.bus.write32(base + 0x24, (1u32 << irq::VIA).swap_bytes());
    m.bus.set_irq(irq::VIA, true);
    m.bus.write32(base + 0x18, 0x8000_0000u32.swap_bytes());
    assert!(m.bus.irq_pending(), "bank 0's event is still there");
}
