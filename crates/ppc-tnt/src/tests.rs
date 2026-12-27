use super::*;

/// What `stwbrx` of `v` puts on the bus: the word with its bytes swapped.
fn le(v: u32) -> u32 {
    v.swap_bytes()
}

/// A configuration read on Bandit: the address register, then the data
/// window, both little-endian as the firmware reaches them.
fn bandit_read(bus: &mut TntBus, addr: u32) -> u32 {
    bus.write32(BANDIT_BASE + 0x80_0000, le(addr));
    le(bus.read32(BANDIT_BASE + 0xC0_0000))
}

fn bandit_write(bus: &mut TntBus, addr: u32, v: u32) {
    bus.write32(BANDIT_BASE + 0x80_0000, le(addr));
    bus.write32(BANDIT_BASE + 0xC0_0000, le(v));
}

/// A type 0 configuration address: device `dev` by its one-hot IDSEL bit.
fn idsel(dev: u32, reg: u32) -> u32 {
    1 << dev | reg
}

#[test]
fn the_604_reads_its_version_and_keeps_hid1_and_l2cr() {
    let mut m = Pm8500::new(8);
    assert_eq!(m.cpu.model, CpuModel::Ppc604);
    assert_eq!(m.cpu.read_spr(287) >> 16, 4, "PVR version 4");
    assert!(!m.cpu.model.has_altivec());
    // Neither the 7400's PLL bits in HID1 nor its self-clearing L2CR bits.
    m.cpu.write_spr(1009, 0xF000_0001);
    assert_eq!(m.cpu.read_spr(1009), 0xF000_0001);
    m.cpu.write_spr(1017, 0x0020_0801);
    assert_eq!(m.cpu.read_spr(1017), 0x0020_0801);
}

#[test]
fn bandit_decodes_type_0_addresses_by_idsel() {
    let mut bus = TntBus::new(8);
    // Bandit itself at device 11, Grand Central at 16.
    assert_eq!(bandit_read(&mut bus, idsel(BANDIT_DEV, 0)), 0x0001_106B);
    assert_eq!(bandit_read(&mut bus, idsel(BANDIT_DEV, 8)) >> 8, 0x06_0000);
    assert_eq!(bandit_read(&mut bus, idsel(GC_DEV, 0)), 0x0002_106B);
    // An empty slot, two IDSEL bits at once, a type 1 address, another
    // function: nobody answers.
    assert_eq!(bandit_read(&mut bus, idsel(13, 0)), 0xFFFF_FFFF);
    assert_eq!(bandit_read(&mut bus, 3 << 11), 0xFFFF_FFFF);
    assert_eq!(bandit_read(&mut bus, 0x0001_0001), 0xFFFF_FFFF);
    assert_eq!(bandit_read(&mut bus, idsel(GC_DEV, 0x100)), 0xFFFF_FFFF);
    // The address register reads back as written.
    bus.write32(BANDIT_BASE + 0x80_0000, le(idsel(GC_DEV, 0x10)));
    assert_eq!(le(bus.read32(BANDIT_BASE + 0x80_0000)), idsel(GC_DEV, 0x10));
}

#[test]
fn grand_central_s_base_register_sizes_to_128_kb() {
    let mut bus = TntBus::new(8);
    bandit_write(&mut bus, idsel(GC_DEV, 0x10), 0xFFFF_FFFF);
    assert_eq!(bandit_read(&mut bus, idsel(GC_DEV, 0x10)), 0xFFFE_0000);
    bandit_write(&mut bus, idsel(GC_DEV, 0x10), GC_BASE);
    assert_eq!(bandit_read(&mut bus, idsel(GC_DEV, 0x10)), GC_BASE);
    // A byte write to the command register changes one lane.
    bus.write32(BANDIT_BASE + 0x80_0000, le(idsel(GC_DEV, 4)));
    bus.write8(BANDIT_BASE + 0xC0_0000, 0x06);
    assert_eq!(bandit_read(&mut bus, idsel(GC_DEV, 4)) & 0xFF, 0x06);
}

#[test]
fn control_answers_on_the_chaos_bus_with_its_two_windows() {
    let mut bus = TntBus::new(8);
    let read = |bus: &mut TntBus, reg: u32| {
        bus.write32(CHAOS_BASE + 0x80_0000, le(idsel(11, reg)));
        le(bus.read32(CHAOS_BASE + 0xC0_0000))
    };
    assert_eq!(read(&mut bus, 0), 0x0003_106B);
    for (reg, size) in [(0x14, 0x1000u32), (0x18, 0x400_0000)] {
        bus.write32(CHAOS_BASE + 0x80_0000, le(idsel(11, reg)));
        bus.write32(CHAOS_BASE + 0xC0_0000, 0xFFFF_FFFF);
        assert_eq!(read(&mut bus, reg), !(size - 1), "BAR at {reg:#x}");
    }
}

fn gc32(bus: &mut TntBus, off: u32) -> u32 {
    le(bus.read32(GC_BASE + off))
}

fn gc32_write(bus: &mut TntBus, off: u32, v: u32) {
    bus.write32(GC_BASE + off, le(v));
}

#[test]
fn grand_central_latches_rising_edges_and_clears_them() {
    let mut bus = TntBus::new(8);
    gc32_write(&mut bus, 0x24, 1 << irq::VIA);
    bus.set_irq(irq::VIA, true);
    assert!(bus.irq_pending());
    assert_eq!(gc32(&mut bus, 0x20), 1 << irq::VIA);
    // The level stays; the event goes when acknowledged and does not come
    // back while the line is held.
    gc32_write(&mut bus, 0x28, 1 << irq::VIA);
    assert_eq!(gc32(&mut bus, 0x20), 0);
    bus.set_irq(irq::VIA, true);
    assert!(!bus.irq_pending());
    assert_eq!(gc32(&mut bus, 0x2C), 1 << irq::VIA | LEVEL_IDLE_HIGH);
    // Events read through the mask; a falling edge is no event outside
    // 68k mode.
    bus.set_irq(irq::SCC_A, true);
    assert_eq!(gc32(&mut bus, 0x20), 0, "SCC A is masked");
    assert_eq!(bus.int_event, 1 << irq::SCC_A);
    gc32_write(&mut bus, 0x28, 0x8000_0000);
    assert_eq!(bus.int_event, 0, "bit 31 clears every event");
    bus.set_irq(irq::VIA, false);
    assert_eq!(bus.int_event, 0);
}

#[test]
fn in_68k_mode_a_cleared_source_is_an_event_too() {
    let mut bus = TntBus::new(8);
    gc32_write(&mut bus, 0x24, INT_68K_MODE | 1 << irq::VIA);
    bus.set_irq(irq::VIA, true);
    gc32_write(&mut bus, 0x28, INT_68K_MODE);
    assert!(!bus.irq_pending());
    // The 68k code clears the VIA's flag: the nanokernel is told, and
    // finds the level low when it looks.
    bus.set_irq(irq::VIA, false);
    assert!(bus.irq_pending());
    assert_eq!(gc32(&mut bus, 0x2C), LEVEL_IDLE_HIGH);
}

#[test]
fn the_via_s_timer_reaches_grand_central() {
    let mut bus = TntBus::new(8);
    gc32_write(&mut bus, 0x24, 1 << irq::VIA);
    let via = |reg: u32| GC_BASE + 0x16000 + 0x200 * reg;
    // Enable timer 2's interrupt and start it with a short count.
    bus.write8(via(14), 0x80 | 0x20);
    bus.write8(via(8), 10);
    bus.write8(via(9), 0);
    bus.advance(REAL_MIPS * 100);
    assert!(bus.irq_pending(), "{:08x}", bus.int_event);
    // Reading the counter's low byte clears the flag: the line drops.
    bus.read8(via(8));
    assert_eq!(bus.int_level & 1 << irq::VIA, 0);
}

#[test]
fn nvram_is_reached_a_page_at_a_time() {
    let mut bus = TntBus::new(8);
    // The page as the ROM writes it, `stwbrx` of `address >> 5`.
    let addr = 0x1254u32;
    bus.write32(GC_BASE + NVRAM_PAGE, le(addr >> 5));
    for i in 0..4 {
        bus.write8(
            GC_BASE + NVRAM_DATA + ((addr & 0x1F) + i) * 16,
            0xA0 + i as u8,
        );
    }
    assert_eq!(bus.nvram[0x1254..0x1258], [0xA0, 0xA1, 0xA2, 0xA3]);
    // The Mac OS's routine: a halfword store of the page byte-swapped (the
    // register is a little-endian halfword). A byte store sets the low
    // byte.
    bus.write16(GC_BASE + NVRAM_PAGE, 0x9200);
    assert_eq!(bus.read8(GC_BASE + NVRAM_DATA + 0x14 * 16), 0xA0);
    bus.write16(GC_BASE + NVRAM_PAGE, 0x9B00);
    bus.write8(GC_BASE + NVRAM_DATA + 0x17 * 16, 0x01);
    assert_eq!(bus.nvram[0x1377], 0x01, "XPRAM byte $77, the driver type");
    bus.write8(GC_BASE + NVRAM_PAGE, 0);
    bus.write8(GC_BASE + NVRAM_DATA + 31 * 16, 0x5A);
    assert_eq!(bus.nvram[31], 0x5A);
    assert_eq!(bus.read8(GC_BASE + NVRAM_DATA + 31 * 16), 0x5A);
}

/// The start-up disk chosen from outside is there at the first read of its
/// record after the ROM has signed a blank extended PRAM, and only then.
#[test]
fn the_start_up_record_is_put_in_when_the_rom_reads_it() {
    let mut bus = TntBus::new(8);
    let record = |bus: &mut TntBus| {
        bus.write16(GC_BASE + NVRAM_PAGE, 0x9B00);
        [0u32, 1, 2, 3].map(|i| bus.read8(GC_BASE + NVRAM_DATA + (0x18 + i) * 16))
    };
    bus.startup_record = Some([0x10, 1, 0, 1]);
    assert_eq!(record(&mut bus), [0; 4], "not signed");
    bus.nvram[0x130C..0x1310].copy_from_slice(b"NuMc");
    assert_eq!(record(&mut bus), [0x10, 1, 0, 1]);
    bus.write8(GC_BASE + NVRAM_DATA + 0x18 * 16, 8);
    assert_eq!(record(&mut bus), [8, 1, 0, 1], "the Mac's own choice stays");
}

#[test]
fn the_board_identifies_itself() {
    let mut bus = TntBus::new(8);
    // Hammerhead: one byte a register, in the top byte of a word.
    assert_eq!(bus.read32(HAMMERHEAD_BASE) >> 24, 0x39);
    assert_eq!(
        bus.read8(HAMMERHEAD_BASE + 0x20),
        hammerhead::MOTHERBOARD_8500
    );
    assert_eq!(bus.read32(HAMMERHEAD_BASE + 0x30) >> 24, 0x60, "50 MHz bus");
    assert_eq!(bus.read32(HAMMERHEAD_BASE + 0xB0) >> 24, 0x10);
    // Bank registers keep what is written.
    bus.write32(HAMMERHEAD_BASE + hammerhead::BANK_BASE + 0x10, 0x1000_0000);
    assert_eq!(
        bus.read32(HAMMERHEAD_BASE + hammerhead::BANK_BASE + 0x10),
        0x1000_0000
    );
    // Grand Central's board register, read with `lwbrx`: bit 8 is the
    // "emmo" jumper's absence, bit 14 fast SCSI.
    assert_eq!(le(bus.read32(GC_BASE + 0x1A000)), 0xC13F);
    assert_eq!(bus.read8(GC_BASE + 0x1A001), 0xC1);
    // The Ethernet address ROM.
    assert_eq!(bus.read8(GC_BASE + 0x19000), 0x08);
    assert_eq!(bus.read8(GC_BASE + 0x19020), 0x07);
}

#[test]
fn the_scc_s_channel_a_is_the_console() {
    let mut bus = TntBus::new(8);
    // A control (`+0x13020`) and data (`+0x13030`) in the escc layout;
    // A data at `+0x12006` in the Mac-compatible one.
    bus.write8(GC_BASE + 0x13030, b'o');
    bus.write8(GC_BASE + 0x12006, b'k');
    assert_eq!(bus.console, b"ok");
}

#[test]
fn ram_and_rom_are_where_the_processor_looks() {
    let mut m = Pm8500::new(8);
    let mut rom = vec![0u8; ROM_SIZE];
    for i in 0..4 {
        let at = 0x30_0100 + 4 * i;
        rom[at..at + 4].copy_from_slice(&0x6000_0000u32.to_be_bytes());
    }
    assert!(m.load_rom(&rom));
    assert!(!m.load_rom(&rom[..0x1000]), "only a 4 MB ROM");
    assert_eq!(m.bus.read32(0xFFF0_0100), 0x6000_0000, "the reset vector");
    m.bus.write32(0x1000, 0x1234_5678);
    assert_eq!(m.bus.read16(0x1002), 0x5678);
    // The processor starts at the reset vector (no-ops there).
    m.run(4);
    assert_eq!(m.cpu.pc, 0xFFF0_0110);
}

#[test]
fn a_saved_state_restores_the_machine() {
    let rom: Vec<u8> = (0..ROM_SIZE).map(|i| (i * 7) as u8).collect();
    let mut m = Pm8500::new(8);
    m.load_rom(&rom);
    m.cpu.pc = 0x0000_3000;
    m.cpu.gpr[5] = 0xDEAD_BEEF;
    m.bus.write32(0x2000, 0xCAFE_F00D);
    m.bus.write32(GC_BASE + NVRAM_PAGE, le(2));
    m.bus.write8(GC_BASE + NVRAM_DATA, 0x77);
    gc32_write(&mut m.bus, 0x24, 0x8004_0000);
    let state = m.save_state();

    let mut n = Pm8500::new(8);
    n.load_rom(&rom);
    n.load_state(&state).expect("loads");
    assert_eq!((n.cpu.pc, n.cpu.gpr[5]), (0x3000, 0xDEAD_BEEF));
    assert_eq!(n.bus.read32(0x2000), 0xCAFE_F00D);
    assert_eq!(n.bus.nvram[0x40], 0x77);
    assert_eq!(n.bus.int_enable, 0x8004_0000);
    assert_eq!(n.cpu.model, CpuModel::Ppc604);

    // Another ROM refuses it; so does a cut-short state.
    let mut other = Pm8500::new(8);
    other.load_rom(&vec![1; ROM_SIZE]);
    assert!(other
        .load_state(&state)
        .unwrap_err()
        .contains("different ROM"));
    assert!(n.load_state(&state[..10]).is_err());
}

/// A reset (the emulator's, or Cuda's when the Mac OS restarts) starts the
/// processor and the devices over and keeps memory, NVRAM, the clock, the
/// monitor, the VRAM size and the disks.
#[test]
fn a_reset_starts_over_and_keeps_memory_nvram_and_the_disks() {
    let rom: Vec<u8> = (0..ROM_SIZE).map(|i| (i * 7) as u8).collect();
    let mut m = Pm8500::with_vram(8, 4);
    m.load_rom(&rom);
    m.bus.control.set_monitor(control::Monitor::RGB_12);
    m.bus.write32(0x2000, 0xCAFE_F00D);
    m.bus.nvram[0x1377] = 1;
    m.bus.cuda.seconds = 1234;
    m.attach_internal_disk(0, vec![0x5A; 512 * 8]);
    m.attach_external_disk(3, vec![0xA5; 512 * 8]);
    gc32_write(&mut m.bus, 0x24, 0x8004_0000);
    m.cpu.pc = 0x3000;
    m.reset();
    assert_eq!(m.resets, 1);
    assert_eq!(m.cpu.pc, 0xFFF0_0100, "the reset vector");
    assert_eq!(m.cpu.model, CpuModel::Ppc604);
    assert_eq!(m.bus.int_enable, 0, "the devices start over");
    assert_eq!(m.bus.read32(0x2000), 0xCAFE_F00D);
    assert_eq!(m.bus.nvram[0x1377], 1);
    assert_eq!(m.bus.cuda.seconds, 1234);
    assert_eq!(m.bus.control.monitor, control::Monitor::RGB_12);
    assert_eq!(m.bus.control.vram.len(), 2 * control::BANK);
    assert_eq!(m.bus.rom, rom);
    assert_eq!(m.bus.internal.disk_at(0), Some(&[0x5A; 512 * 8][..]));
    assert_eq!(m.bus.external.disk_at(3), Some(&[0xA5; 512 * 8][..]));
    // Cuda's restart command pulls the reset line while the machine runs.
    m.bus.cuda.reset_requested = true;
    m.run(256);
    assert_eq!(m.resets, 2);
    assert!(!m.bus.cuda.reset_requested);
}

#[test]
fn peek_reads_ram_and_rom_only() {
    let rom: Vec<u8> = (0..ROM_SIZE).map(|i| (i * 7) as u8).collect();
    let mut m = Pm8500::new(8);
    m.load_rom(&rom);
    m.bus.ram[0x100] = 0x42;
    assert_eq!(m.bus.peek8(0x100), Some(0x42));
    assert_eq!(m.bus.peek8(ROM_BASE + 3), Some(21));
    assert_eq!(m.bus.peek8(GC_BASE), None);
    assert_eq!(m.bus.peek8(0x80_0000), None, "past the RAM");
}

#[test]
fn an_i2c_request_to_an_absent_device_gets_cudas_error_packet() {
    // What System 7.5.3's 'gpch' 750 asks for Gestalt 'tv  ': the TV
    // models' video decoder at $41. Nothing is on the 8500's I2C bus, so
    // Cuda says so; an empty answer made the Mac OS think it was there.
    let mut m = Pm8500::new(16);
    assert_eq!(
        m.bus.cuda.process(&[1, 0x22, 0x41, 0, 0]),
        vec![2, 5, 1, 0x22]
    );
    assert_eq!(
        m.bus.cuda.process(&[1, 0x25, 0x28, 0, 0x29]),
        vec![2, 5, 1, 0x25]
    );
    // A state saved with the old setting loads with the board's.
    m.bus.cuda.i2c_errors = false;
    let state = m.save_state();
    let mut other = Pm8500::new(16);
    other.load_state(&state).expect("loads");
    assert_eq!(
        other.bus.cuda.process(&[1, 0x22, 0x41, 0, 0]),
        vec![2, 5, 1, 0x22]
    );
    // A reset keeps it.
    other.reset();
    assert_eq!(
        other.bus.cuda.process(&[1, 0x22, 0x41, 0, 0]),
        vec![2, 5, 1, 0x22]
    );
}
