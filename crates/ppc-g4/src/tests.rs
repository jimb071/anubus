//! Unit tests of the Sawtooth's bus and devices (no ROM needed).

use crate::pmu::{self, Pmu, TACK, TREQ};
use crate::*;
use mac_devices::via6522::{Via6522, IRQ_SR};
use ppc_core::Bus;

/// A configuration read through the PCI bridge's windows, as the boot ROM
/// does it (`stwbrx` to the address register, `lwbrx` from the data window).
fn config_read(bus: &mut G4Bus, bridge: usize, dev: u8, func: u8, reg: u32) -> u32 {
    let base = BRIDGE_BASE[bridge];
    let addr = (1u32 << dev) | u32::from(func) << 8 | (reg & 0xFC);
    bus.write32(base + 0x80_0000, addr.swap_bytes());
    bus.read32(base + 0xC0_0000 + (reg & 7)).swap_bytes()
}

fn config_write(bus: &mut G4Bus, bridge: usize, dev: u8, reg: u32, v: u32) {
    let base = BRIDGE_BASE[bridge];
    bus.write32(
        base + 0x80_0000,
        ((1u32 << dev) | (reg & 0xFC)).swap_bytes(),
    );
    bus.write32(base + 0xC0_0000 + (reg & 7), v.swap_bytes());
}

#[test]
fn the_bridges_list_uninorth_keylargo_and_usb_and_size_keylargos_window() {
    let mut bus = G4Bus::new(16);
    assert_eq!(config_read(&mut bus, 0, DEV_HOST, 0, 0), 0x0020_106B);
    assert_eq!(config_read(&mut bus, 1, DEV_HOST, 0, 0), 0x001F_106B);
    assert_eq!(config_read(&mut bus, 2, DEV_HOST, 0, 0), 0x001E_106B);
    assert_eq!(config_read(&mut bus, 1, DEV_KEYLARGO, 0, 0), 0x0022_106B);
    assert_eq!(config_read(&mut bus, 1, DEV_USB[0], 0, 8) >> 8, 0x0C_0310);
    // An empty slot reads all ones.
    assert_eq!(config_read(&mut bus, 1, 13, 0, 0), 0xFFFF_FFFF);
    // KeyLargo's BAR answers the size probe and then decodes its window.
    config_write(&mut bus, 1, DEV_KEYLARGO, 0x10, 0xFFFF_FFFF);
    assert_eq!(config_read(&mut bus, 1, DEV_KEYLARGO, 0, 0x10), 0xFFF8_0000);
    config_write(&mut bus, 1, DEV_KEYLARGO, 0x10, 0x8000_0000);
    assert_eq!(bus.keylargo_base(), 0x8000_0000);
    // The programmer's button GPIO reads released (bit 1 high).
    assert_eq!(bus.read8(0x8000_0061) & 2, 2);
}

#[test]
fn uninorth_registers_and_the_spd_eeprom_answer() {
    let mut bus = G4Bus::new(128);
    bus.write32(UNI_N_BASE + 0x70, 2);
    assert_eq!(bus.read32(UNI_N_BASE + 0x70), 2);
    // A one-byte SPD read through the I2C cell's byte registers (`+3` of
    // each 16-byte slot, as the ROM addresses them).
    let r = |n: u32| UNI_N_I2C + 3 + 0x10 * n;
    bus.write8(r(0), 0x0C);
    bus.write8(r(5), 0x50 << 1 | 1);
    bus.write8(r(6), 5);
    bus.write8(r(1), i2c::CTL_XADDR);
    assert_eq!(bus.read8(r(2)) & i2c::STATUS_LASTAAK, i2c::STATUS_LASTAAK);
    bus.write8(r(3), i2c::ISR_ADDR);
    bus.write8(r(1), i2c::CTL_AAK);
    assert_eq!(bus.read8(r(7)), 1, "one module bank");
    bus.write8(r(3), i2c::ISR_DATA);
    assert_eq!(bus.read8(r(3)), i2c::ISR_STOP);
}

/// Drive the PMU handshake the way Linux's `via-pmu.c` does.
struct Rig {
    via: Via6522,
    pmu: Pmu,
}

impl Rig {
    fn new() -> Rig {
        let mut via = Via6522::new();
        via.write(2, TREQ); // DDRB: TREQ is the Mac's output
        via.write(0, TREQ); // idle high
        let pmu = Pmu::new();
        pmu.connect(&mut via);
        Rig { via, pmu }
    }

    fn settle(&mut self) {
        for _ in 0..8 {
            self.pmu.advance(4, &mut self.via);
        }
    }

    fn byte(&mut self, out: Option<u8>) -> u8 {
        if let Some(b) = out {
            self.via.write(11, 0x1C);
            self.via.write(10, b);
        } else {
            self.via.write(11, 0x0C);
            self.via.read(10);
        }
        self.via.write(0, 0);
        self.settle();
        assert_eq!(self.via.pb_pins() & TACK, 0, "TACK answers TREQ");
        assert!(self.via.ifr & IRQ_SR != 0);
        let v = self.via.read(10);
        self.via.write(0, TREQ);
        self.settle();
        assert_eq!(self.via.pb_pins() & TACK, TACK, "TACK released");
        v
    }

    fn packet(&mut self, bytes: &[u8], reply: usize) -> Vec<u8> {
        for &b in bytes {
            self.byte(Some(b));
        }
        (0..reply).map(|_| self.byte(None)).collect()
    }
}

#[test]
fn the_pmu_reads_the_clock_and_keeps_extended_pram() {
    let mut r = Rig::new();
    r.pmu.clock = 0xB800_0010;
    assert_eq!(r.packet(&[pmu::cmd::READ_RTC], 4), [0xB8, 0, 0, 0x10]);
    // WRITE_XPRAM has a variable send length: command, length, address,
    // count, data.
    r.packet(&[pmu::cmd::WRITE_XPRAM, 4, 0x10, 2, 0xAB, 0xCD], 0);
    assert_eq!(r.pmu.pram[0x10..0x12], [0xAB, 0xCD]);
    // READ_XPRAM: a variable reply, length first.
    assert_eq!(
        r.packet(&[pmu::cmd::READ_XPRAM, 0x10, 2], 3),
        [2, 0xAB, 0xCD]
    );
    assert_eq!(r.packet(&[pmu::cmd::GET_VERSION], 1), [0x0C]);
    assert_eq!(r.pmu.history.len(), 4);
}

/// Shut Down as the Mac OS 9.2.2 sends it: 0x7E and 'MATT', no length
/// byte, then one byte read back. Only the signature powers off.
#[test]
fn the_pmu_powers_off_for_shutdown_with_its_signature() {
    let mut r = Rig::new();
    // Power events (0x8F) as the Mac OS sends them at the Finder: a length
    // byte, three data bytes, a length-prefixed reply; the stream stays in
    // step after it.
    assert_eq!(r.packet(&[0x8F, 3, 0, 8, 0xEA], 1), [0]);
    assert_eq!(r.pmu.history.last().unwrap().0, [0x8F, 0, 8, 0xEA]);
    // Then 0x80 with four bytes and 0x82 with none, then the next command.
    r.packet(&[0x80, 0, 0, 0x69, 0x79], 0);
    r.packet(&[0x82], 0);
    assert_eq!(r.packet(&[pmu::cmd::GET_COVER], 1), [pmu::ENV_AC_POWER]);
    assert_eq!(
        r.packet(&[pmu::cmd::SHUTDOWN, b'M', b'A', b'T', b'X'], 1),
        [0]
    );
    assert!(!r.pmu.shutdown, "a wrong signature");
    // The next command is understood: the packet ended where it should.
    assert_eq!(r.packet(&[pmu::cmd::GET_VERSION], 1), [0x0C]);
    assert_eq!(
        r.packet(&[pmu::cmd::SHUTDOWN, b'M', b'A', b'T', b'T'], 1),
        [0]
    );
    assert!(r.pmu.shutdown);
}

#[test]
fn the_openpic_delivers_by_priority_and_ends_with_eoi() {
    let mut m = mpic::Mpic::new();
    // Unmasked sources 3 (priority 5, vector 0x33) and 7 (priority 8).
    m.write(0x10000 + 0x20 * 3, 5 << 16 | 0x33);
    m.write(0x10000 + 0x20 * 7, 8 << 16 | 0x77);
    m.write(0x20080, 0);
    assert!(!m.irq());
    m.set_source(3, true);
    m.set_source(7, true);
    assert!(m.irq());
    assert_eq!(m.read(0x200A0), 0x77, "the higher priority first");
    assert!(!m.irq(), "source 3 waits below the one in service");
    // Level-triggered: the device drops its line before the end of
    // interrupt, otherwise it is delivered again.
    m.set_source(7, false);
    m.write(0x200B0, 0);
    assert!(m.irq());
    assert_eq!(m.read(0x200A0), 0x33);
    m.write(0x200B0, 0);
    // Masked again: spurious.
    m.write(0x10000 + 0x20 * 7, 0x8000_0000 | 8 << 16 | 0x77);
    m.set_source(3, false);
    assert_eq!(m.read(0x200A0), 0xFF);
}

/// An edge-sensitive source (sense bit 22 clear, as Mac OS X sets the
/// ATA cells' DBDMA sources) keeps a pulse that ended before the processor
/// took it, masked or not, until it is acknowledged; a level-sensitive one
/// is pending only while held high. Held high, a level-sensitive source is
/// delivered again after the end of interrupt; an edge-sensitive one is
/// not: one rising edge, one interrupt, however long the DBDMA pulse lasts
/// (Mac OS 9.2.2 and Mac OS X both make the CD cell's source `0x0C`
/// edge-sensitive, and neither needs a second delivery).
#[test]
fn the_openpic_latches_an_edge_until_it_is_acknowledged() {
    let mut m = mpic::Mpic::new();
    let vpr = |n: u32| 0x10000 + 0x20 * n;
    m.write(vpr(0x0C), 0x8000_0000 | 8 << 16 | 0x0C); // edge, masked
    m.write(vpr(0x14), 0x0040_0000 | 8 << 16 | 0x14); // level
    m.write(0x80, 0);
    // The DMA pulse comes and goes while the source is masked.
    m.set_source(0x0C, true);
    m.set_source(0x0C, false);
    assert!(!m.irq());
    m.write(vpr(0x0C), 8 << 16 | 0x0C);
    assert!(m.irq(), "the edge was kept");
    assert_ne!(m.read(vpr(0x0C)) & 0x4000_0000, 0, "active");
    assert_eq!(m.read(0x200A0), 0x0C);
    m.write(0x200B0, 0);
    assert!(!m.irq(), "one delivery per edge");
    // A pulse that outlasts the handler: taken once, and not again at the
    // end of interrupt while the line is still high.
    m.set_source(0x0C, true);
    assert!(m.irq());
    assert_eq!(m.read(0x200A0), 0x0C);
    m.write(0x200B0, 0);
    assert!(m.source_level(0x0C), "the pulse is still up");
    assert!(!m.irq(), "no second delivery of the same edge");
    assert_eq!(m.read(0x200A0), 0xFF, "spurious: nothing is pending");
    m.set_source(0x0C, false);
    // An edge that comes while one is in service waits for the end of
    // interrupt.
    m.set_source(0x0C, true);
    assert_eq!(m.read(0x200A0), 0x0C);
    m.set_source(0x0C, false);
    m.edge(0x0C);
    assert!(!m.irq(), "in service");
    m.write(0x200B0, 0);
    assert_eq!(m.read(0x200A0), 0x0C, "the second edge");
    m.write(0x200B0, 0);
    assert!(!m.irq());
    // A level source's pulse that ended is gone.
    m.set_source(0x14, true);
    m.set_source(0x14, false);
    assert!(!m.irq());
    m.set_source(0x14, true);
    assert_eq!(m.read(0x200A0), 0x14);
    m.write(0x200B0, 0);
    assert!(m.irq(), "still held: delivered again");
}

/// What a driver that follows OpenPIC to the letter does (Mac OS X's):
/// reset through the global configuration register, find everything
/// masked, set each source up masked and unmask it, then take an
/// interrupt with the source masked for the handler's duration. The
/// processor's own registers are used without its number.
#[test]
fn the_openpic_resets_masked_and_serves_a_driver_that_masks_while_it_handles() {
    let mut m = mpic::Mpic::new();
    // Level-sensitive, as Mac OS X sets the PMU's source (`00480019`).
    const LEVEL: u32 = 0x0040_0000;
    m.write(0x10000 + 0x20 * 0x19, LEVEL | 4 << 16 | 0x19);
    m.write(0x10A0, 0x0005_0040);
    m.write(0x1020, 0x8000_0000);
    assert_eq!(m.read(0x1020) & 0x8000_0000, 0, "the reset is over at once");
    assert_eq!(m.read(0x1000) >> 16 & 0x7FF, 63, "64 sources");
    assert_eq!(m.read(0x1000) >> 8 & 0x1F, 0, "one processor");
    for n in 0..64 {
        assert_eq!(m.read(0x10000 + 0x20 * n), 0x8000_0000, "source {n}");
    }
    for off in [
        0x10A0, 0x10B0, 0x10C0, 0x10D0, 0x1120, 0x1160, 0x11A0, 0x11E0,
    ] {
        assert_eq!(m.read(off), 0x8000_0000, "{off:#X}");
    }
    assert_eq!(
        m.read(0x80),
        0xF,
        "nothing gets through until it is lowered"
    );
    m.write(0x1020, 0x2000_0000);
    m.write(0x10E0, 0xFF);
    m.write(0x10000 + 0x20 * 0x19, 0x8000_0000 | LEVEL | 4 << 16 | 0x19);
    m.write(0x10010 + 0x20 * 0x19, 1);
    m.write(0x80, 0);
    assert_eq!(m.read(0x20080), 0, "one register at both addresses");
    m.set_source(0x19, true);
    assert!(!m.irq(), "still masked");
    assert_eq!(m.read(0xA0), 0xFF, "an acknowledge now is spurious");
    m.write(0x10000 + 0x20 * 0x19, LEVEL | 4 << 16 | 0x19);
    assert!(m.irq());
    assert_ne!(m.read(0x10000 + 0x20 * 0x19) & 0x4000_0000, 0, "active");
    assert_eq!(m.read(0xA0), 0x19);
    assert!(!m.irq());
    // The handler masks the source, ends the interrupt, quiets the
    // device and unmasks: no second delivery in between.
    m.write(0x10000 + 0x20 * 0x19, 0x8000_0000 | LEVEL | 4 << 16 | 0x19);
    m.write(0xB0, 0);
    assert!(!m.irq(), "masked, though its line is still up");
    m.set_source(0x19, false);
    m.write(0x10000 + 0x20 * 0x19, LEVEL | 4 << 16 | 0x19);
    assert!(!m.irq());
    // An end of interrupt with nothing in service changes nothing.
    m.write(0xB0, 0);
    m.set_source(0x19, true);
    assert_eq!(m.read(0x200A0), 0x19);
    // A priority at or below the task priority waits.
    m.write(0x200B0, 0);
    m.write(0x80, 4);
    assert!(!m.irq());
    m.write(0x80, 3);
    assert!(m.irq());
}

#[test]
fn an_ata_disk_on_keylargos_ata_4_cell_answers_identify_with_its_interrupt() {
    let mut bus = G4Bus::new(16);
    config_write(&mut bus, 1, DEV_KEYLARGO, 0x10, 0x8000_0000);
    // A 1 MB disk on ata-4 (the `hd` alias), master.
    bus.keylargo.ata[0].attach(0, mac_devices::ata::Drive::disk(vec![0; 1 << 20]));
    let base = 0x8000_0000 + ata::CELL_BASE[0];
    bus.write8(base + 0x60, 0xA0); // device: master
    bus.write8(base + 0x70, 0xEC); // IDENTIFY DEVICE
                                   // The drive takes its time over the command.
    bus.advance(400_000);
    let status = bus.read8(base + 0x160);
    assert_eq!(status & 0x08, 0x08, "DRQ: {status:02X}");
    assert!(bus.keylargo.ata[0].lines().0, "drive interrupt");
    let mut id = Vec::new();
    for _ in 0..256 {
        let w = bus.read16(base);
        id.push(w.swap_bytes());
    }
    // Words 60-61: the number of sectors (1 MB = 2048).
    assert_eq!(u32::from(id[60]) | u32::from(id[61]) << 16, 2048);
    assert_eq!(bus.read8(base + 0x70) & 0x08, 0, "all data taken");
    // Its DBDMA channel answers at +0x8A00 (little-endian words).
    let dma = 0x8000_0000 + ata::DMA_BASE[0];
    bus.write32(dma + 0x0C, 0x0012_3450u32.swap_bytes());
    assert_eq!(bus.read32(dma + 0x0C).swap_bytes(), 0x0012_3450);
    // Another cell (ata-3, the `cd` alias) is empty: nothing drives it.
    assert_eq!(bus.read8(0x8000_0000 + ata::CELL_BASE[1] + 0x70), 0);
}

/// A restart (the PMU's reset command, the desktop's Reset) keeps the ATA
/// drives with their media; it used to drop them, so that after Mac OS X's
/// Installer restarted there was no disk to start from.
#[test]
fn a_reset_keeps_the_ata_drives_and_their_media() {
    let mut m = Sawtooth::new(16);
    m.attach_disk(0, 0, vec![0x5A; 1 << 20]);
    m.attach_cdrom(1, 0, Some(vec![0xC3; 2048 * 4]));
    m.bus.keylargo.ata[0].ata.drives[0].as_mut().unwrap().dirty = true;
    m.reset();
    let hd = m.bus.keylargo.ata[0]
        .drive(0)
        .expect("the hard disk is still there");
    assert_eq!(hd.image.as_ref().unwrap()[1000], 0x5A);
    assert!(hd.dirty, "a disk written before the restart is still saved");
    let cd = m.bus.keylargo.ata[1]
        .drive(0)
        .expect("the CD drive is still there");
    assert_eq!(cd.image.as_ref().unwrap()[0], 0xC3, "its disc too");
    // The drives answer after the restart.
    config_write(&mut m.bus, 1, DEV_KEYLARGO, 0x10, 0x8000_0000);
    let base = 0x8000_0000 + ata::CELL_BASE[0];
    m.bus.write8(base + 0x60, 0xA0);
    m.bus.write8(base + 0x70, 0xEC);
    m.bus.advance(400_000);
    assert_eq!(m.bus.read8(base + 0x160) & 0x08, 0x08, "IDENTIFY's data");
}

/// A restart keeps what the guest and the desktop count on and nothing
/// stale: the flash's NVRAM (Open Firmware's `boot-device`), the write
/// checks of `ANUBUS_VERIFY_WRITES` and their log of the last 256 writes;
/// but not an OpenPIC edge latched before it, which a driver unmasking
/// the source after the restart must not be handed.
#[test]
fn a_reset_keeps_the_nvram_and_the_write_log_and_forgets_latched_edges() {
    let mut m = Sawtooth::new(16);
    m.attach_disk(0, 0, vec![0; 1 << 20]);
    let mut nvram = m.nvram_image();
    nvram[0x100..0x110].copy_from_slice(b"boot-device=hd:,");
    assert!(m.load_nvram_image(&nvram));
    let ata = &mut m.bus.keylargo.ata[0].ata;
    ata.verify_writes = true;
    ata.write_log.push_back((0, 1234, 8));
    ata.write_mismatches = 1;
    let vpr = |n: u32| 0x10000 + 0x20 * n;
    let pic = &mut m.bus.keylargo.mpic;
    pic.write(vpr(0x0C), 0x8000_0000 | 8 << 16 | 0x0C); // edge, masked
    pic.write(0x80, 0);
    pic.set_source(0x0C, true);
    pic.set_source(0x0C, false);
    m.reset();
    assert_eq!(m.nvram_image(), nvram, "the NVRAM");
    let ata = &m.bus.keylargo.ata[0].ata;
    assert!(ata.verify_writes);
    assert_eq!(ata.write_log.back(), Some(&(0, 1234, 8)));
    assert_eq!(ata.write_mismatches, 1);
    let pic = &mut m.bus.keylargo.mpic;
    pic.write(vpr(0x0C), 8 << 16 | 0x0C);
    pic.write(0x80, 0);
    assert!(!pic.irq(), "an edge from before the restart");
}

/// The monitor stays plugged into the Rage 128 across a restart: the card
/// comes back in its power-on state with the same EDID.
#[test]
fn a_reset_keeps_the_monitor_on_the_rage_128() {
    let mut m = Sawtooth::new(16);
    m.bus.attach_rage128_as(0x524C);
    let crt = mac_devices::ddc::edid_for(1280, 1024);
    m.bus.rage.as_mut().unwrap().ddc = mac_devices::ddc::Eeprom::new(crt.clone());
    m.reset();
    assert_eq!(m.bus.rage.as_ref().expect("the card").ddc.image, crt);
}

/// And across a state load: the state has no monitor in it, so the one
/// plugged in now stays (it was the default monitor's EDID, which put a
/// Desktop (CRT) run back on a 1600x1200 monitor after each load).
#[test]
fn a_state_load_keeps_the_monitor_on_the_rage_128() {
    let mut m = Sawtooth::new(16);
    m.bus.attach_rage128_as(0x524C);
    let state = m.save_state();
    let crt = mac_devices::ddc::edid_for(1024, 768);
    m.bus.rage.as_mut().unwrap().ddc = mac_devices::ddc::Eeprom::new(crt.clone());
    m.load_state(&state).expect("the state loads");
    assert_eq!(m.bus.rage.as_ref().expect("the card").ddc.image, crt);
}

/// A state load keeps the session's write checks and their record, as a
/// restart does: they are not in the state. The state's NVRAM comes in.
#[test]
fn a_state_load_keeps_the_write_checks_and_brings_the_states_nvram() {
    let mut m = Sawtooth::new(16);
    m.attach_disk(0, 0, vec![0; 1 << 20]);
    let mut nvram = m.nvram_image();
    nvram[0x100..0x110].copy_from_slice(b"boot-device=hd:,");
    assert!(m.load_nvram_image(&nvram));
    let state = m.save_state();
    let ata = &mut m.bus.keylargo.ata[0].ata;
    ata.verify_writes = true;
    ata.write_log.push_back((0, 1234, 8));
    ata.write_mismatches = 1;
    let mut later = nvram.clone();
    later[0x100..0x110].copy_from_slice(b"boot-device=cd:,");
    assert!(m.load_nvram_image(&later));
    m.load_state(&state).expect("the state loads");
    assert_eq!(m.nvram_image(), nvram, "the state's NVRAM");
    let ata = &m.bus.keylargo.ata[0].ata;
    assert!(ata.verify_writes, "the write checks");
    assert_eq!(ata.write_log.back(), Some(&(0, 1234, 8)));
    assert_eq!(ata.write_mismatches, 1);
    assert!(m.save_state() == state, "and nothing of them in the state");
}

#[test]
fn the_flash_nvram_answers_at_both_of_its_addresses() {
    let mut bus = G4Bus::new(16);
    // Erase the second block through Open Firmware's address and program
    // a byte through the Mac OS's (`0xFF00_6000`).
    bus.write8(0xFFF0_6000, 0x20);
    bus.write8(0xFFF0_6000, 0xD0);
    assert_eq!(bus.read8(0xFFF0_6123), flash::STATUS_READY);
    bus.write8(0xFF00_6000, 0xFF);
    assert_eq!(bus.read8(0xFF00_6123), 0xFF);
    bus.write8(0xFF00_6010, 0x40);
    bus.write8(0xFF00_6010, 0x5A);
    bus.write8(0xFFF0_6010, 0xFF);
    assert_eq!(bus.read8(0xFFF0_6010), 0x5A);
    assert_eq!(bus.read8(0xFF00_6010), 0x5A);
    // The rest of the ROM stays read-only and mirrored every 1 MB.
    bus.rom[0x100] = 0x7C;
    bus.write8(0xFFF0_0100, 0x00);
    assert_eq!(bus.read8(0xFFF0_0100), 0x7C);
    assert_eq!(bus.read8(0xFF10_0100), 0x7C);
}

#[test]
fn the_board_identity_is_written_into_a_sawtooth_configuration_record() {
    let mut rom = vec![0xFFu8; ROM_SIZE];
    let r = CONFIG_RECORD;
    rom[r..r + 4].copy_from_slice(&[0xC9, 0x9C, 0x20, 0xC1]);
    let sum = adler32(&rom[r..r + 0x7C]);
    rom[r + 0x7C..r + 0x80].copy_from_slice(&sum.to_be_bytes());
    let mut m = Sawtooth::new(16);
    assert!(m.load_rom(&rom));
    assert_eq!(m.board_id(), BOARD_ID);
    let rec = &m.bus.rom[r..r + 0x80];
    assert_eq!(adler32(&rec[..0x7C]).to_be_bytes(), rec[0x7C..]);
    // The image as given, and records of other machines, are left alone.
    assert!(m.load_rom_exact(&rom));
    assert_eq!(m.board_id(), 0x20C1);
    rom[r + 3] = 0xC4;
    assert!(m.load_rom(&rom));
    assert_eq!(m.board_id(), 0x20C4);
}

#[test]
fn the_usb_controllers_answer_at_their_base_address_registers() {
    let mut bus = G4Bus::new(16);
    // Open Firmware's assignment: usb@18 at 0x8008_1000, usb@19 at 0x8008_0000.
    let set_bar = |bus: &mut G4Bus, dev: u8, v: u32| {
        bus.write32(0xF280_0000, ((1u32 << dev) | 0x10).swap_bytes());
        bus.write32(0xF2C0_0000, v.swap_bytes());
    };
    set_bar(&mut bus, DEV_USB[0], 0x8008_1000);
    set_bar(&mut bus, DEV_USB[1], 0x8008_0000);
    // HcRevision, little-endian.
    assert_eq!(bus.read32(0x8008_1000).swap_bytes(), 0x10);
    assert_eq!(bus.read32(0x8008_0000).swap_bytes(), 0x10);
    // Go operational with the HCCA in RAM: the frame number reaches it.
    bus.write32(0x8008_1018, 0x0000_8000u32.swap_bytes());
    bus.write32(0x8008_1004, 0x80u32.swap_bytes());
    bus.advance(2_000_000);
    assert!(bus.usb[0].frames > 0);
    assert_ne!(u16::from_le_bytes([bus.ram[0x8080], bus.ram[0x8081]]), 0);
    assert_eq!(
        bus.usb[1].frames, 0,
        "the other controller is still in reset"
    );
}

#[test]
fn keylargos_timer_counts_at_18_432_mhz_and_can_be_zeroed() {
    let mut bus = G4Bus::new(16);
    config_write(&mut bus, 1, DEV_KEYLARGO, 0x10, 0x8000_0000);
    let lo = 0x8000_0000 + keylargo::TIMER_LO;
    let hi = 0x8000_0000 + keylargo::TIMER_HI;
    // Zero it the way the Mac OS ROM's trampoline does (stwbrx).
    bus.write32(lo, 0);
    bus.write32(hi, 0);
    // One device second at 100 MIPS: 100 million instructions.
    bus.mips = 100;
    bus.advance(100_000_000);
    let count =
        u64::from(bus.read32(lo).swap_bytes()) | u64::from(bus.read32(hi).swap_bytes()) << 32;
    assert!(
        count.abs_diff(keylargo::TIMER_HZ) < 1000,
        "a second of the timer: {count}"
    );
    // What the trampoline computes: timer ticks over 0xFFFFF time-base
    // ticks (here 2 instructions each) give the time-base frequency.
    bus.write32(lo, 0);
    bus.write32(hi, 0);
    bus.advance(2 * 0xF_FFFF);
    let n = u64::from(bus.read32(lo).swap_bytes());
    let tb_hz = keylargo::TIMER_HZ * 0xF_FFFF / n;
    assert!(tb_hz.abs_diff(50_000_000) < 500_000, "time base {tb_hz} Hz");
}

#[test]
fn the_rage128_sits_on_the_agp_bus_with_its_frame_buffer_and_registers() {
    let mut bus = G4Bus::new(16);
    bus.attach_rage128();
    assert_eq!(config_read(&mut bus, 0, DEV_RAGE, 0, 0), 0x5046_1002);
    assert_eq!(config_read(&mut bus, 0, DEV_RAGE, 0, 8) >> 8, 0x03_0000);
    // BAR sizing and assignment as Open Firmware does it on the AGP bus.
    let bar = |bus: &mut G4Bus, n: u32, v: u32| {
        bus.write32(
            0xF080_0000,
            ((1u32 << DEV_RAGE) | (0x10 + 4 * n)).swap_bytes(),
        );
        bus.write32(0xF0C0_0000, v.swap_bytes());
        bus.read32(0xF0C0_0000).swap_bytes()
    };
    assert_eq!(
        bar(&mut bus, 0, 0xFFFF_FFFF),
        0xFC00_0008,
        "64 MB, prefetchable"
    );
    assert_eq!(
        bar(&mut bus, 2, 0xFFFF_FFFF),
        0xFFFF_C000,
        "16 KB of registers"
    );
    bar(&mut bus, 0, 0x9000_0000);
    bar(&mut bus, 2, 0x9800_0000);
    // Video RAM through the aperture, registers through BAR2.
    bus.write32(0x9000_1000, 0x1234_5678);
    assert_eq!(bus.read32(0x9000_1000), 0x1234_5678);
    assert_eq!(
        bus.read32(0x9800_0000 + rage128::reg::CONFIG_MEMSIZE)
            .swap_bytes(),
        rage128::VRAM_BYTES as u32
    );
    // The AGP bus's other slot is empty.
    assert_eq!(config_read(&mut bus, 0, 0x11, 0, 0), 0xFFFF_FFFF);
}

/// The Radeon 7500 in the AGP slot: its IDs and subsystem (read-only),
/// its BARs as Open Firmware sizes them (128 MB of frame-buffer window,
/// prefetchable; 256 bytes of I/O; 64 KB of registers), video RAM and
/// registers behind them, and the expansion ROM Anubus builds for it
/// (`55AA`, a PCI data structure naming `1002:5157`) once enabled.
#[test]
fn the_radeon_sits_on_the_agp_bus_with_its_windows_and_rom() {
    let mut bus = G4Bus::new(16);
    bus.attach_rage128_as(rage128::radeon::DEVICE);
    assert!(bus.rage.as_ref().unwrap().is_radeon());
    assert_eq!(config_read(&mut bus, 0, DEV_RAGE, 0, 0), 0x5157_1002);
    assert_eq!(config_read(&mut bus, 0, DEV_RAGE, 0, 8) >> 8, 0x03_0000);
    assert_eq!(config_read(&mut bus, 0, DEV_RAGE, 0, 0x2C), 0x013A_1002);
    config_write(&mut bus, 0, DEV_RAGE, 0x2C, 0);
    assert_eq!(
        config_read(&mut bus, 0, DEV_RAGE, 0, 0x2C),
        0x013A_1002,
        "read-only"
    );
    assert_eq!(config_read(&mut bus, 0, DEV_RAGE, 0, 0x3C) >> 8 & 0xFF, 1);
    let mut size = |n: u32| {
        config_write(&mut bus, 0, DEV_RAGE, 0x10 + 4 * n, 0xFFFF_FFFF);
        config_read(&mut bus, 0, DEV_RAGE, 0, 0x10 + 4 * n)
    };
    assert_eq!(size(0), 0xF800_0008, "128 MB, prefetchable");
    assert_eq!(size(1), 0xFFFF_FF01, "256 bytes of I/O");
    assert_eq!(size(2), 0xFFFF_0000, "64 KB of registers");
    config_write(&mut bus, 0, DEV_RAGE, 0x10, 0x9800_0000);
    config_write(&mut bus, 0, DEV_RAGE, 0x18, 0x9000_0000);
    bus.write32(0x9800_1000, 0x1234_5678);
    assert_eq!(bus.read32(0x9800_1000), 0x1234_5678);
    // The second aperture is the same video RAM.
    assert_eq!(bus.read32(0x9C00_1000), 0x1234_5678);
    assert_eq!(
        bus.read32(0x9000_0000 + rage128::reg::CONFIG_MEMSIZE)
            .swap_bytes(),
        rage128::radeon::VRAM_BYTES as u32
    );
    assert_eq!(
        bus.read32(0x9000_0000 + rage128::reg::CONFIG_APER_0_BASE)
            .swap_bytes(),
        0x9800_0000
    );
    // The expansion ROM: sized, placed, enabled, then read.
    config_write(&mut bus, 0, DEV_RAGE, 0x30, 0xFFFF_F800);
    let rom_size = !(config_read(&mut bus, 0, DEV_RAGE, 0, 0x30) & !0x7FF) + 1;
    assert_eq!(rom_size, mac_devices::radeon_rom::ROM_BYTES as u32);
    config_write(&mut bus, 0, DEV_RAGE, 0x30, 0x9100_0001);
    assert_eq!(bus.read16(0x9100_0000), 0x55AA);
    let pcir = u32::from(bus.read8(0x9100_0018)) | u32::from(bus.read8(0x9100_0019)) << 8;
    assert_eq!(bus.read32(0x9100_0000 + pcir), u32::from_be_bytes(*b"PCIR"));
    assert_eq!(bus.read16(0x9100_0000 + pcir + 4).swap_bytes(), 0x1002);
    assert_eq!(bus.read16(0x9100_0000 + pcir + 6).swap_bytes(), 0x5157);
}

/// The Radeon and UniNorth's AGP bridge are AGP devices to software: the
/// capability list in both configuration spaces (the Radeon's power
/// management, then AGP 4x/2x/1x; the bridge's AGP 2x/1x), the command
/// register writable in its defined bits, and the Radeon's registers
/// mirroring its configuration space at `0xF00` (`AGP_COMMAND` at `0xF60`).
#[test]
fn the_radeon_and_the_agp_bridge_carry_agp_capabilities() {
    let mut bus = G4Bus::new(16);
    bus.attach_rage128_as(rage128::radeon::DEVICE);
    let rd = |bus: &mut G4Bus, dev: u8, reg: u32| config_read(bus, 0, dev, 0, reg);
    assert_ne!(rd(&mut bus, DEV_RAGE, 4) & 1 << 20, 0, "capability list");
    assert_eq!(rd(&mut bus, DEV_RAGE, 0x34) & 0xFF, 0x50);
    assert_eq!(
        rd(&mut bus, DEV_RAGE, 0x50) & 0xFFFF,
        0x5801,
        "PM, then 0x58"
    );
    assert_eq!(
        rd(&mut bus, DEV_RAGE, 0x58) & 0xFF_FFFF,
        0x20_0002,
        "AGP 2.0"
    );
    assert_eq!(rd(&mut bus, DEV_RAGE, 0x5C), agp::RADEON_STATUS);
    // The command bits stick (reserved ones read 0); the status word too.
    config_write(&mut bus, 0, DEV_RAGE, 0x60, 0xFFFF_FFFF);
    assert_eq!(rd(&mut bus, DEV_RAGE, 0x60), agp::COMMAND_BITS);
    config_write(&mut bus, 0, DEV_RAGE, 0x04, 0x0000_0006);
    assert_ne!(
        rd(&mut bus, DEV_RAGE, 4) & 1 << 20,
        0,
        "kept over a command write"
    );
    config_write(&mut bus, 0, DEV_RAGE, 0x60, 0x1F00_0302);
    // The bridge.
    assert_ne!(rd(&mut bus, DEV_HOST, 4) & 1 << 20, 0);
    let cap = rd(&mut bus, DEV_HOST, 0x34) & 0xFF;
    assert_eq!(cap, u32::from(agp::HOST_CAP));
    assert_eq!(rd(&mut bus, DEV_HOST, cap) & 0xFF, 2);
    assert_eq!(rd(&mut bus, DEV_HOST, cap + 4), agp::HOST_STATUS);
    // Its AGP logic reads idle, also after a write.
    config_write(&mut bus, 0, DEV_HOST, u32::from(agp::STATUS), 0);
    assert_eq!(
        rd(&mut bus, DEV_HOST, u32::from(agp::STATUS)) & agp::IDLE,
        agp::IDLE
    );
    // The mirror in the registers, as ATI's drivers read `AGP_COMMAND`.
    config_write(&mut bus, 0, DEV_RAGE, 0x18, 0x9000_0000);
    assert_eq!(bus.read32(0x9000_0F60).swap_bytes(), 0x1F00_0302);
    assert_eq!(bus.read32(0x9000_0F00).swap_bytes(), 0x5157_1002);
    bus.write32(0x9000_0F60, 0x0000_0101u32.swap_bytes());
    assert_eq!(rd(&mut bus, DEV_RAGE, 0x60), 0x101);
    // The Rage 128 has none of it.
    let mut r128 = G4Bus::new(16);
    r128.attach_rage128();
    assert_eq!(rd(&mut r128, DEV_RAGE, 4) & 1 << 20, 0);
    assert_eq!(rd(&mut r128, DEV_HOST, 4) & 1 << 20, 0);
}

/// UniNorth's GART: a bus address in the aperture through the table (a
/// little-endian page address, bit 0 valid), others unchanged, nothing
/// while translation is off.
#[test]
fn the_agp_gart_maps_aperture_pages_to_system_memory() {
    let table = |pa: u32| match pa {
        0x1_0000 => 0x0034_5001,
        0x1_0004 => 0x0012_3000, // not valid
        _ => 0,
    };
    // 4 MB aperture at bus 0x8000_0000, table at 0x1_0000.
    let regs = (0x1_0001, 0x8000_0000, agp::GART_ENABLE);
    assert_eq!(agp::translate(regs, 0x8000_0123, table), 0x0034_5123);
    assert_eq!(
        agp::translate(regs, 0x8000_1010, table),
        0x8000_1010,
        "invalid"
    );
    assert_eq!(
        agp::translate(regs, 0x8040_0000, table),
        0x8040_0000,
        "outside"
    );
    assert_eq!(
        agp::translate(regs, 0x7FFF_FFFC, table),
        0x7FFF_FFFC,
        "below"
    );
    let off = (0x1_0001, 0x8000_0000, 0);
    assert_eq!(agp::translate(off, 0x8000_0123, table), 0x8000_0123);
}

/// The Radeon's command processor through the machine: the ring in AGP
/// space (Mac OS 9's layout: video RAM at the BAR's address, AGP from
/// `0xA000_0000`, the bridge's GART mapping it), its scratch register
/// written back to system memory, and a 2D fill from the ring landing in
/// video RAM (the Radeon's pitch/offset: 64-byte pitch units, 1 KB
/// offset units, GPU addresses).
#[test]
fn the_radeon_runs_its_ring_from_agp_memory_and_fills() {
    use mac_devices::radeon_cp::cp;
    let mut bus = G4Bus::new(16);
    bus.attach_rage128_as(rage128::radeon::DEVICE);
    config_write(&mut bus, 0, DEV_RAGE, 0x10, 0x9800_0000);
    config_write(&mut bus, 0, DEV_RAGE, 0x18, 0x9000_0000);
    // The GART: a 4 MB aperture at bus 0, its first page at 0x20_0000.
    let host = bus.bridges[0].function(DEV_HOST, 0).unwrap();
    host.write(u32::from(agp::GART_BASE), 0x0010_0001);
    host.write(u32::from(agp::AGP_BASE), 0);
    host.write(u32::from(agp::GART_CTRL), agp::GART_ENABLE);
    bus.ram[0x10_0000..0x10_0004].copy_from_slice(&0x0020_0001u32.to_le_bytes());
    let w = |bus: &mut G4Bus, reg: u32, v: u32| bus.write32(0x9000_0000 + reg, v.swap_bytes());
    w(&mut bus, cp::MC_FB_LOCATION, 0x9BFF_9800);
    w(&mut bus, cp::MC_AGP_LOCATION, 0xFFFF_A000);
    w(&mut bus, cp::CP_RB_BASE, 0xA000_0000);
    w(&mut bus, cp::CP_RB_CNTL, 6 | 2 << 16 | cp::RB_NO_UPDATE);
    w(&mut bus, cp::SCRATCH_ADDR, 0x0068_2000);
    w(&mut bus, cp::SCRATCH_UMSK, 1);
    w(&mut bus, rage128::reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF_1FFF);
    // The stream, big-endian as the processor writes it: a solid fill of
    // 4x2 pixels at (2, 1) on a 32-bit surface of pitch 256 bytes at the
    // start of video RAM, then the fence.
    let gmc = 2 | 13 << 4 | 6 << 8 | 0xF0 << 16 | 2 << 24 | 1 << 28 | 1 << 30;
    let pitch_offset = (256 / 64) << 22 | (0x9800_0000u32 >> 10);
    let stream = [
        3 << 30 | 0x9A << 8 | 4 << 16, // PAINT_MULTI, 5 dwords
        gmc,
        pitch_offset,
        0x00AB_CDEF,
        2 << 16 | 1,
        4 << 16 | 2,
        (cp::SCRATCH_REG0 >> 2),
        0x1234,
    ];
    for (k, d) in stream.iter().enumerate() {
        bus.ram[0x20_0000 + 4 * k..][..4].copy_from_slice(&d.to_be_bytes());
    }
    w(&mut bus, cp::CP_RB_WPTR, stream.len() as u32);
    let r = bus.rage.as_ref().unwrap();
    assert_eq!(r.reg(cp::CP_RB_RPTR), stream.len() as u32);
    let px = |x: usize, y: usize| {
        let i = y * 256 + x * 4;
        u32::from_le_bytes([r.vram[i], r.vram[i + 1], r.vram[i + 2], r.vram[i + 3]])
    };
    assert_eq!(px(2, 1), 0xAB_CDEF);
    assert_eq!(px(5, 2), 0xAB_CDEF);
    assert_eq!(px(1, 1), 0);
    assert_eq!(px(6, 1), 0);
    assert_eq!(px(2, 3), 0);
    assert_eq!(
        bus.ram[0x68_2000..0x68_2004],
        0x1234u32.to_le_bytes(),
        "the fence"
    );
}

/// A `G4SAWTH5` state of a G4 with the Radeon brings it back as the
/// Radeon (the chip is not in the state, its device ID is), with its mode
/// and video RAM, over a machine that had the Rage 128.
#[test]
fn a_state_brings_back_the_radeon() {
    let mut m = Sawtooth::new(16);
    m.bus.attach_rage128_as(rage128::radeon::DEVICE);
    {
        let r = m.bus.rage.as_mut().unwrap();
        r.write(rage128::reg::CRTC_H_TOTAL_DISP, 127 << 16, !0);
        r.write(rage128::reg::CRTC_V_TOTAL_DISP, 767 << 16, !0);
        r.write(rage128::reg::CRTC_PITCH, 128, !0);
        r.write(rage128::reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8, !0);
        r.vram[0x30_0000] = 0xA5;
    }
    let mode = m.bus.rage.as_ref().unwrap().mode();
    assert_eq!(mode.map(|m| (m.0, m.1, m.2)), Some((1024, 768, 32)));
    let state = m.save_state();
    let mut other = Sawtooth::new(16);
    other.bus.attach_rage128();
    other.load_state(&state).expect("the state loads");
    assert_eq!(other.bus.rage_device, Some(rage128::radeon::DEVICE));
    let r = other.bus.rage.as_ref().unwrap();
    assert!(r.is_radeon());
    assert_eq!(r.mode(), mode);
    assert_eq!(r.vram[0x30_0000], 0xA5);
    assert!(other.save_state() == state);
    // And a restart keeps the Radeon in the slot.
    other.reset();
    assert!(other.bus.rage.as_ref().unwrap().is_radeon());
}

/// The GPIOs' level bit (1) is the pin, not what software wrote: Open
/// Firmware writes the programmer's button register and then reads it, and
/// a stored 0 read as "held" (it then reset its settings and stopped at its
/// prompt on every start).
#[test]
fn a_gpio_reads_its_pin_level_not_the_written_bit() {
    let mut kl = crate::keylargo::KeyLargo::new();
    let b = crate::keylargo::GPIO_PROGRAMMER_BUTTON as u32;
    let rom = None;
    for v in [0x00, 0x04, 0x01] {
        kl.write(b, v, 1, &mut [], rom);
        // An input (bit 2 clear) reads the line, idle high; an output
        // (bit 2 set) reads what it drives (bit 0).
        let expect = if v & 4 != 0 { 0 } else { 2 };
        assert_eq!(kl.read(b, 1, &mut []) & 2, expect, "after {v:#x}");
    }
    kl.write(b, 0x00, 1, &mut [], rom);
    kl.set_gpio_input(crate::keylargo::GPIO_PROGRAMMER_BUTTON, false);
    assert_eq!(kl.read(b, 1, &mut []) & 2, 0, "pressed");
    kl.write(b, 0x05, 1, &mut [], rom);
    assert_eq!(kl.read(b, 1, &mut []) & 2, 2, "driven high");
}

/// The processor card's EEPROM on UniNorth's I2C bus describes a 1 MB L2
/// cache in the form the boot ROM decodes into L2CR.
#[test]
fn the_processor_card_eeprom_describes_the_l2_cache() {
    let bus = G4Bus::new(64);
    let e = &bus.uni_n_i2c.devices[&(0, 0x56)];
    assert_eq!(e[0x80], 0xC9, "present");
    assert_eq!(e[0x9C], 1, "L2 fitted");
    // log2(size): 0x12-0x15 are what the ROM accepts.
    assert_eq!(1 << e[0x9D], 1 << 20);
    // Ratio 2:1, SRAM type index 1 (of 0-4).
    assert_eq!(e[0x9F] & 0xF, 1);
    assert!(e[0xA0] & 0xF <= 4);
}

/// The USB controllers have an interrupt pin (Open Firmware then gives
/// their nodes `interrupts`, which the Mac OS's OHCI driver needs), and
/// software cannot change it.
#[test]
fn the_usb_functions_have_a_read_only_interrupt_pin() {
    let mut bus = G4Bus::new(64);
    for dev in DEV_USB {
        let f = bus.bridges[1].function(dev, 0).expect("usb");
        assert_eq!((f.read(0x3C) >> 8) & 0xFF, 1, "INTA#");
        f.write(0x3C, 0x0000_0017);
        assert_eq!(
            f.read(0x3C) & 0xFFFF,
            0x0117,
            "the line is software's, the pin is not"
        );
    }
}

/// Command-Option-O-F held from power-on is reported again after each bus
/// reset (Open Firmware resets the bus before it looks at the keys).
#[test]
fn keys_held_at_power_on_are_reported_after_a_bus_reset() {
    let mut m = Sawtooth::new(64);
    m.hold_open_firmware_keys();
    let k = m.usb_keyboard().expect("plugged in");
    k.reports.clear();
    k.reset();
    k.configuration = 1;
    match k.data_in(1, 8) {
        crate::hid::Handshake::Ack(r) => {
            assert_eq!(r[0], 0x0C, "Command and Option");
            assert!(
                r[2..].contains(&0x12) && r[2..].contains(&0x09),
                "O and F: {r:02X?}"
            );
        }
        other => panic!("{other:?}"),
    }
    m.release_open_firmware_keys();
    assert_eq!(
        m.usb_keyboard().unwrap().reports.back().unwrap()[..3],
        [0, 0, 0]
    );
}

/// The USB mouse's right button is its own: pressed and released while
/// the left is held, the left stays held.
#[test]
fn the_usb_mouse_reports_its_right_button_apart_from_the_left() {
    let mut m = Sawtooth::new(64);
    m.usb_mouse().expect("plugged in").reports.clear();
    m.mouse_button(true);
    m.usb_mouse_button(1, true);
    m.usb_mouse_button(1, false);
    m.mouse_button(false);
    let buttons: Vec<u8> = m
        .usb_mouse()
        .unwrap()
        .reports
        .iter()
        .map(|r| r[0])
        .collect();
    assert_eq!(buttons, [1, 3, 1, 0]);
}

/// KeyLargo's DAVBus cell, its Screamer and the output DBDMA channel: the
/// codec takes commands, a DBDMA program in RAM plays 16-bit stereo frames
/// at 44,100 Hz in device time, the host stream carries them, the program's
/// interrupt reaches the OpenPIC on the channel's source, and a LOAD_QUAD
/// stamps the half-buffer with `FRAME_COUNT` at KeyLargo's address.
#[test]
fn keylargos_screamer_plays_a_dbdma_program_and_interrupts() {
    use mac_devices::dbdma::{cmd, status};
    let mut kl = keylargo::KeyLargo::new();
    let mut ram = vec![0u8; 0x10000];
    // The processor stores big-endian; the cell's registers are
    // little-endian words.
    let w = |kl: &mut keylargo::KeyLargo, ram: &mut [u8], off: u32, le: u32| {
        kl.write(off, le.swap_bytes(), 4, ram, None);
    };
    let codec = |addr: u32, data: u32| addr << 12 | data;
    // 44,100 Hz, both outputs unmuted at full volume.
    w(&mut kl, &mut ram, keylargo::SOUND_BASE, 0);
    for (a, d) in [(1, 0), (2, 0), (4, 0)] {
        w(&mut kl, &mut ram, keylargo::SOUND_BASE + 0x10, codec(a, d));
    }
    assert_eq!(kl.screamer.codec_writes, 3);
    assert_eq!(kl.screamer.rate(), 44_100);
    assert!(kl.screamer.gain().iter().all(|g| *g > 0));
    // Where KeyLargo sits (the bus sets it when the processor writes).
    kl.screamer.quad_base = Some(0x8000_0000 + keylargo::SOUND_BASE);
    // 1,024 frames of a square wave, big-endian (BYTE_SWAP clear).
    for f in 0..1024usize {
        let v: i16 = if f / 32 % 2 == 0 { 8000 } else { -8000 };
        for c in 0..2 {
            ram[0x2000 + 4 * f + 2 * c..0x2000 + 4 * f + 2 * c + 2]
                .copy_from_slice(&v.to_be_bytes());
        }
    }
    let desc = |ram: &mut [u8], at: usize, command: u16, req: u16, address: u32| {
        ram[at..at + 2].copy_from_slice(&req.to_le_bytes());
        ram[at + 2..at + 4].copy_from_slice(&command.to_le_bytes());
        ram[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        ram[at + 8..at + 16].fill(0);
    };
    // LOAD_QUAD of FRAME_COUNT (key 6, a device register) into its own
    // cmdDep, the frames with interrupt-always, then STOP.
    desc(
        &mut ram,
        0x1000,
        cmd::LOAD_QUAD << 12 | 6 << 8,
        4,
        0x8001_4050,
    );
    desc(
        &mut ram,
        0x1010,
        cmd::OUTPUT_LAST << 12 | 3 << 4,
        4096,
        0x2000,
    );
    desc(&mut ram, 0x1020, cmd::STOP << 12, 0, 0);
    ram[0x1008..0x100C].fill(0xEE);
    w(&mut kl, &mut ram, keylargo::SOUND_BASE + 0x50, 0x1234);
    // The channel's OpenPIC source unmasked.
    kl.mpic.write(
        0x10000 + 0x20 * keylargo::irq::SOUND_OUT_DMA,
        5 << 16 | 0x40,
    );
    kl.mpic.write(0x20080, 0);
    w(&mut kl, &mut ram, 0x880C, 0x1000);
    w(&mut kl, &mut ram, 0x8800, status::RUN << 16 | status::RUN);
    assert_eq!(
        &ram[0x1008..0x100C],
        &0x1234u32.to_le_bytes(),
        "FRAME_COUNT stamped"
    );
    // 1,024 frames at 44,100 Hz are 182,000 device cycles.
    let mut interrupted = false;
    for _ in 0..2_000 {
        kl.advance(100, &mut ram, None);
        interrupted |= kl.mpic.irq();
    }
    assert!(interrupted, "the OUTPUT_LAST's interrupt");
    assert!(
        kl.screamer.frames_played >= 1024,
        "{}",
        kl.screamer.frames_played
    );
    let mut pcm = Vec::new();
    kl.screamer.drain(&mut pcm);
    let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 4000, "the square wave came out: peak {peak}");
    assert!(pcm.iter().any(|v| *v < -4000) && pcm.iter().any(|v| *v > 4000));
}

/// The sound output channel's interrupt, as Mac OS X 10.2 programs it: a
/// ring of OUTPUT_MORE descriptors whose last one interrupts and branches
/// back, with the OpenPIC source edge-sensitive. A handler that takes the
/// interrupt and ends it at once (Mac OS X's is that short) gets it once a
/// pass through the ring: its driver counts a pass at every interrupt, and
/// with the source delivered again while the model's pulse lasted it
/// counted about 80 a pass and placed what programs played where the
/// hardware was not. With the source level-sensitive the line is held for
/// the pulse, as before.
#[test]
fn a_sound_ring_interrupts_once_a_pass_on_an_edge_sensitive_source() {
    use mac_devices::dbdma::{cmd, status};
    for level in [false, true] {
        let mut kl = keylargo::KeyLargo::new();
        let mut ram = vec![0u8; 0x10000];
        let w = |kl: &mut keylargo::KeyLargo, ram: &mut [u8], off: u32, le: u32| {
            kl.write(off, le.swap_bytes(), 4, ram, None);
        };
        // 44,100 Hz, unmuted.
        w(&mut kl, &mut ram, keylargo::SOUND_BASE, 0);
        let desc = |ram: &mut [u8], at: usize, command: u16, address: u32, dep: u32| {
            ram[at..at + 2].copy_from_slice(&128u16.to_le_bytes());
            ram[at + 2..at + 4].copy_from_slice(&command.to_le_bytes());
            ram[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
            ram[at + 8..at + 12].copy_from_slice(&dep.to_le_bytes());
            ram[at + 12..at + 16].fill(0);
        };
        // Two blocks of 32 frames; the second interrupts and branches back
        // (i = 3, b = 3: always).
        desc(&mut ram, 0x1000, cmd::OUTPUT_MORE << 12, 0x2000, 0);
        desc(
            &mut ram,
            0x1010,
            cmd::OUTPUT_MORE << 12 | 3 << 4 | 3 << 2,
            0x2080,
            0x1000,
        );
        let sense = if level { 1 << 22 } else { 0 };
        kl.mpic.write(
            0x10000 + 0x20 * keylargo::irq::SOUND_OUT_DMA,
            sense | 5 << 16 | 0x40,
        );
        kl.mpic.write(0x20080, 0);
        assert_eq!(
            kl.mpic.is_level_sensitive(keylargo::irq::SOUND_OUT_DMA),
            level
        );
        w(&mut kl, &mut ram, 0x880C, 0x1000);
        w(&mut kl, &mut ram, 0x8800, status::RUN << 16 | status::RUN);
        // A pass is 64 frames, about 11,400 device cycles; ten of them.
        let (mut delivered, mut held) = (0, false);
        for _ in 0..12_000 {
            kl.advance(10, &mut ram, None);
            held |= kl.mpic.source_level(keylargo::irq::SOUND_OUT_DMA);
            if kl.mpic.irq() {
                assert_eq!(kl.mpic.read(0x200A0), 0x40, "the channel's vector");
                kl.mpic.write(0x200B0, 0);
                delivered += 1;
            }
        }
        let passes = kl.sound_dma[0].descriptors / 2;
        assert!(passes >= 9, "{passes} passes");
        if level {
            assert!(held, "the line is held for the pulse");
            assert!(delivered >= passes, "{delivered} for {passes} passes");
        } else {
            assert!(!held, "an edge source's line is not held");
            assert_eq!(delivered, passes, "once a pass");
        }
    }
}

/// Loads and stores in the frame-buffer window take a direct path ahead of
/// the device chain; a BAR moved by a configuration write moves it at once,
/// and with device logging on the accesses go the long way to be logged.
#[test]
fn the_frame_buffer_direct_path_follows_its_bar_and_the_log() {
    let mut bus = G4Bus::new(16);
    bus.attach_rage128();
    let bar0 = |bus: &mut G4Bus, v: u32| {
        bus.write32(0xF080_0000, ((1u32 << DEV_RAGE) | 0x10).swap_bytes());
        bus.write32(0xF0C0_0000, v.swap_bytes());
    };
    bar0(&mut bus, 0x9000_0000);
    bus.write32(0x9000_0010, 0xA1B2_C3D4);
    bus.write16(0x9000_0014, 0x1122);
    bus.write8(0x9000_0016, 0x33);
    assert_eq!(bus.read32(0x9000_0010), 0xA1B2_C3D4);
    assert_eq!(bus.read32(0x9000_0014) >> 8, 0x11_2233);
    assert_eq!(bus.read16(0x9000_0012), 0xC3D4);
    assert_eq!(bus.read8(0x9000_0011), 0xB2);
    assert!(bus.log.is_empty() && bus.unmapped.is_empty());
    // Moved: the old window answers nothing, the new one has the pixels.
    bar0(&mut bus, 0xA000_0000);
    assert_eq!(bus.read32(0xA000_0010), 0xA1B2_C3D4);
    assert_eq!(bus.read32(0x9000_0010), 0xFFFF_FFFF);
    assert_eq!(bus.unmapped.len(), 1);
    bus.log_io = true;
    bus.write32(0xA000_0020, 7);
    assert_eq!(bus.read32(0xA000_0020), 7);
    assert_eq!(bus.log.len(), 2, "logged");
}

/// The GMAC on the internal PCI bus: its registers through BAR 0 as 32-bit
/// little-endian words, the MII frame register answering for the PHY, and
/// a finished transmit with its interrupt bit reaching OpenPIC source 0x29.
#[test]
fn the_gmac_answers_on_the_internal_bus_and_interrupts() {
    let mut bus = G4Bus::new(16);
    bus.attach_gmac();
    // Open Firmware's assignment (`assigned-addresses`): BAR 0 at F502_0000.
    let cfg = |bus: &mut G4Bus, reg: u32, v: u32| {
        bus.write32(0xF480_0000, ((1u32 << DEV_GMAC) | reg).swap_bytes());
        bus.write32(0xF4C0_0000, v.swap_bytes());
    };
    cfg(&mut bus, 0x10, 0xF502_0000);
    cfg(&mut bus, 0x04, 6);
    let base = 0xF502_0000;
    let w = |bus: &mut G4Bus, o: u32, v: u32| bus.write32(base + o, v.swap_bytes());
    let r = |bus: &mut G4Bus, o: u32| bus.read32(base + o).swap_bytes();
    // The PHY's identity through the MIF, as Open Firmware's miiread asks.
    w(&mut bus, gmac::reg::MIF_FRAME, 0x6002_0000 | 3 << 18);
    assert_eq!(r(&mut bus, gmac::reg::MIF_FRAME) & 0x1_FFFF, 0x1_6212);
    assert_eq!(r(&mut bus, gmac::reg::MIF_CFG) & 0x100, 0x100, "MDI0");
    // One 60-byte frame, its descriptor asking for an interrupt.
    bus.ram[0x3000..0x303C].fill(0x5A);
    bus.ram[0x2000..0x2010].copy_from_slice(
        &[0xC000_003Cu32, 1, 0x3000, 0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    );
    w(&mut bus, gmac::reg::TX_BASE_LO, 0x2000);
    w(&mut bus, gmac::reg::TX_CFG, 1);
    w(&mut bus, gmac::reg::MAC_TXCFG, 1);
    w(&mut bus, gmac::reg::IMASK, !gmac::stat::TX_INTME);
    w(&mut bus, gmac::reg::TX_KICK, 1);
    assert_eq!(bus.enet_take_sent(), vec![vec![0x5A; 60]]);
    bus.advance(64);
    assert!(bus.keylargo.mpic.source_level(gmac::IRQ), "source 0x29");
    r(&mut bus, gmac::reg::STATUS);
    bus.advance(64);
    assert!(!bus.keylargo.mpic.source_level(gmac::IRQ));
    assert_eq!(bus.gmac.as_ref().unwrap().station(), gmac::DEFAULT_MAC);
}

/// The FireWire controller on the internal bus: its identity in
/// configuration space, the registers a driver starts with, the GUID
/// firmware writes once, the PHY through `PhyControl`, a bus reset on an
/// empty bus (this node the root, one self-ID packet in memory, the two
/// events and the interrupt), and packets sent to nobody.
#[test]
fn the_firewire_controller_answers_and_completes_a_bus_reset_alone() {
    let mut bus = G4Bus::new(16);
    assert_eq!(
        config_read(&mut bus, 2, DEV_FIREWIRE, 0, 0),
        0xFFFF_FFFF,
        "absent until attached"
    );
    assert_eq!(bus.read32(UNI_N_BASE), 0);
    bus.attach_firewire();
    bus.attach_firewire();
    // UniNorth is now a revision whose FireWire the firmware uses, and
    // the register is read-only.
    assert_eq!(bus.read32(UNI_N_BASE), u32::from(UNI_N_REV_FIREWIRE));
    bus.write32(UNI_N_BASE, 0x1234_5678);
    assert_eq!(bus.read32(UNI_N_BASE), 7);
    assert_eq!(config_read(&mut bus, 2, DEV_FIREWIRE, 0, 0), 0x0018_106B);
    assert_eq!(config_read(&mut bus, 2, DEV_FIREWIRE, 0, 8) >> 8, 0x0C_0010);
    assert_eq!(
        config_read(&mut bus, 2, DEV_FIREWIRE, 0, 0x3C) >> 8 & 0xFF,
        1
    );
    // The window is 4 KB of memory.
    config_write(&mut bus, 2, DEV_FIREWIRE, 0x10, 0xFFFF_FFFF);
    assert_eq!(config_read(&mut bus, 2, DEV_FIREWIRE, 0, 0x10), 0xFFFF_F000);
    config_write(&mut bus, 2, DEV_FIREWIRE, 0x10, 0xF500_0000);
    config_write(&mut bus, 2, DEV_FIREWIRE, 0x04, 6);
    let base = 0xF500_0000;
    let w = |bus: &mut G4Bus, o: u32, v: u32| bus.write32(base + o, v.swap_bytes());
    let r = |bus: &mut G4Bus, o: u32| bus.read32(base + o).swap_bytes();
    assert_eq!(r(&mut bus, 0x000) >> 16 & 0xFF, 1, "OHCI 1.x");
    assert_eq!(r(&mut bus, 0x01C), u32::from_be_bytes(*b"1394"));
    // The GUID is empty until it is written, and is written once.
    assert_eq!((r(&mut bus, 0x024), r(&mut bus, 0x028)), (0, 0));
    w(&mut bus, 0x024, 0x0005_02FF);
    w(&mut bus, 0x028, 0xFE09_0807);
    w(&mut bus, 0x024, 0x1111_1111);
    w(&mut bus, 0x028, 0x2222_2222);
    assert_eq!(
        (r(&mut bus, 0x024), r(&mut bus, 0x028)),
        (0x0005_02FF, 0xFE09_0807)
    );
    assert_eq!(r(&mut bus, 0x0E8) & 0x8000_0000, 0, "no node ID yet");
    // Four isochronous contexts each way, counted by writing all ones.
    w(&mut bus, 0x098, 0xFFFF_FFFF);
    w(&mut bus, 0x0A8, 0xFFFF_FFFF);
    assert_eq!((r(&mut bus, 0x098), r(&mut bus, 0x0A8)), (0xF, 0xF));
    w(&mut bus, 0x09C, 0xFFFF_FFFF);
    assert_eq!(r(&mut bus, 0x098), 0);
    // Set and clear pairs: LPS and link enable, then a byte store that
    // sets one more bit and clears nothing.
    w(&mut bus, 0x050, 1 << 19);
    w(&mut bus, 0x050, 1 << 17);
    assert_eq!(r(&mut bus, 0x050), 0x000A_0000);
    bus.write8(base + 0x052, 0x04);
    assert_eq!(r(&mut bus, 0x054), 0x000E_0000, "read at either address");
    w(&mut bus, 0x054, 1 << 18);
    assert_eq!(r(&mut bus, 0x050), 0x000A_0000);
    // The PHY: register 2 says extended with two ports, register 0 has
    // cable power and no root yet; the gap count is written and read.
    let phy = |bus: &mut G4Bus, n: u32| -> u32 {
        bus.write32(base + 0x0EC, (0x8000 | n << 8).swap_bytes());
        let v = bus.read32(base + 0x0EC).swap_bytes();
        assert_eq!(v >> 31, 1, "rdDone");
        assert_eq!(v >> 24 & 0xF, n);
        assert_eq!(v & 0x8000, 0, "rdReg reads back clear");
        v >> 16 & 0xFF
    };
    assert_eq!(phy(&mut bus, 2), 0xE2);
    assert_eq!(phy(&mut bus, 0), 0x01);
    w(&mut bus, 0x0EC, 0x4000 | 1 << 8 | 0x05);
    assert_eq!(r(&mut bus, 0x0EC) & 0x4000, 0, "wrReg reads back clear");
    assert_eq!(phy(&mut bus, 1), 0x05);
    assert_eq!(phy(&mut bus, 8), 0, "port 0: nothing connected");

    // A bus reset with self-ID reception on and the interrupts enabled.
    w(&mut bus, 0x064, 0x4000);
    w(&mut bus, 0x0E0, 1 << 9);
    w(
        &mut bus,
        0x088,
        0x8000_0000 | firewire::BUS_RESET | firewire::SELF_ID_COMPLETE,
    );
    bus.advance(64);
    assert!(!bus.keylargo.mpic.source_level(firewire::IRQ));
    w(&mut bus, 0x0EC, 0x4000 | 1 << 8 | 0x40 | 0x05);
    assert_eq!(phy(&mut bus, 1), 0x05, "IBR reads back clear");
    let events = r(&mut bus, 0x080);
    assert_eq!(
        events & 0x3_0000,
        firewire::BUS_RESET | firewire::SELF_ID_COMPLETE
    );
    assert_eq!(r(&mut bus, 0x0E8), 0xC800_FFC0, "valid, root, node 0");
    assert_eq!(phy(&mut bus, 0), 0x03, "root");
    assert_eq!(r(&mut bus, 0x068), 1 << 16 | 12, "generation 1, 12 bytes");
    // (UniNorth's self-ID words are big-endian in memory.)
    let word = |bus: &G4Bus, at: usize| {
        u32::from_be_bytes([
            bus.ram[at],
            bus.ram[at + 1],
            bus.ram[at + 2],
            bus.ram[at + 3],
        ])
    };
    assert_eq!(word(&bus, 0x4000), 1 << 16);
    let packet = word(&bus, 0x4004);
    assert_eq!(packet >> 30, 2, "a self-ID packet");
    assert_eq!(packet >> 24 & 0x3F, 0, "node 0");
    assert_eq!(packet >> 22 & 1, 1, "link active");
    assert_eq!(packet >> 16 & 0x3F, 5, "the gap count");
    assert_eq!(packet & 0xFF, 0x50, "two ports, not connected; no more");
    assert_eq!(word(&bus, 0x4008), !packet);
    bus.advance(64);
    assert!(bus.keylargo.mpic.source_level(firewire::IRQ), "source 0x28");
    // The events are cleared by writing them to the clear register.
    assert_eq!(r(&mut bus, 0x084) & 0x3_0000, 0x3_0000);
    w(
        &mut bus,
        0x084,
        firewire::BUS_RESET | firewire::SELF_ID_COMPLETE,
    );
    bus.advance(64);
    assert!(!bus.keylargo.mpic.source_level(firewire::IRQ));
    // Two packets in the request context's program, each one immediate
    // descriptor (little-endian words) that asks for an interrupt: a PHY
    // packet, which is sent, and a quadlet read from node 1, which nobody
    // acknowledges.
    let put = |bus: &mut G4Bus, at: usize, words: &[u32]| {
        for (k, v) in words.iter().enumerate() {
            bus.ram[at + 4 * k..at + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    let le = |bus: &G4Bus, at: usize| {
        u32::from_le_bytes([
            bus.ram[at],
            bus.ram[at + 1],
            bus.ram[at + 2],
            bus.ram[at + 3],
        ])
    };
    put(
        &mut bus,
        0x5000,
        &[
            0x123C_000C,
            0,
            0x5022,
            0,
            0xE0,
            0x003C_0000,
            !0x003C_0000,
            0,
        ],
    );
    put(
        &mut bus,
        0x5020,
        &[0x123C_000C, 0, 0, 0, 0x0140, 0xFFC1_FFFF, 0xF000_0400, 0],
    );
    w(&mut bus, 0x18C, 0x5002);
    w(&mut bus, 0x180, 0x8000);
    assert_eq!(le(&bus, 0x500C), 0x8411 << 16, "ack_complete");
    assert_eq!(le(&bus, 0x502C), 0x8403 << 16, "evt_missing_ack");
    assert_eq!(
        r(&mut bus, 0x180),
        0x8003,
        "run, not active, the last event"
    );
    assert_eq!(r(&mut bus, 0x18C), 0, "the end of the program");
    assert_eq!(r(&mut bus, 0x080) & 3, 1, "reqTxComplete");
    w(&mut bus, 0x184, 0x8000);
    assert_eq!(r(&mut bus, 0x180) & 0x8000, 0);
    // A receive context that is run never becomes active.
    w(&mut bus, 0x1CC, 0x6001);
    w(&mut bus, 0x1C0, 0x9000);
    assert_eq!(r(&mut bus, 0x1C0), 0x8000);
    assert_eq!(r(&mut bus, 0x1CC), 0x6001);
    // The cycle timer moves when it is looked at.
    let t = r(&mut bus, 0x0F0);
    assert_ne!(r(&mut bus, 0x0F0), t);
    // A soft reset: the registers start over (the bit reads back clear),
    // the PHY and the GUID keep their state.
    w(&mut bus, 0x050, 1 << 16);
    assert_eq!(r(&mut bus, 0x050), 0);
    assert_eq!(r(&mut bus, 0x088), 0);
    assert_eq!(r(&mut bus, 0x0E8) & 0x8000_0000, 0);
    assert_eq!(r(&mut bus, 0x024), 0x0005_02FF);
    assert_eq!(phy(&mut bus, 1), 0x05);
    assert_eq!(bus.firewire.as_ref().unwrap().resets, 1);
}

/// A dumped ROM has no Ethernet address where Open Firmware reads it
/// (`config-block + 0x81`): one is put there; an address already there
/// stays.
#[test]
fn a_blank_ethernet_address_in_the_flash_is_filled_in() {
    let mut rom = vec![0xFF; ROM_SIZE];
    set_mac_address(&mut rom, &gmac::DEFAULT_MAC);
    assert_eq!(rom[MAC_ADDRESS..MAC_ADDRESS + 6], gmac::DEFAULT_MAC);
    let mine = [0x00, 0x0A, 0x95, 1, 2, 3];
    rom[MAC_ADDRESS..MAC_ADDRESS + 6].copy_from_slice(&mine);
    set_mac_address(&mut rom, &gmac::DEFAULT_MAC);
    assert_eq!(rom[MAC_ADDRESS..MAC_ADDRESS + 6], mine);
}

/// The serial ports' receive DMA, as the LocalTalk driver closes it: a
/// FLUSH writes the waiting INPUT descriptor's status (ACTIVE) back, which
/// the driver polls for (as plain storage it never came, and the Mac OS
/// start-up hung once AppleTalk moved to Ethernet).
#[test]
fn a_flushed_serial_dma_channel_writes_its_descriptor_status() {
    let mut bus = G4Bus::new(16);
    let kl = 0x8000_0000u32;
    // BAR 0 of KeyLargo, as Open Firmware sets it.
    bus.write32(0xF280_0000, ((1u32 << DEV_KEYLARGO) | 0x10).swap_bytes());
    bus.write32(0xF2C0_0000, kl.swap_bytes());
    let ch = kl + keylargo::SCC_DMA_BASE + 0x300; // B receive
                                                  // INPUT_LAST of 64 bytes at 0x3000; nothing will arrive.
    let desc = [0x2000_0040u32, 0x3000, 0, 0];
    for (k, v) in desc.iter().enumerate() {
        bus.ram[0x2000 + 4 * k..0x2004 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    bus.write32(ch + 0x0C, 0x2000u32.swap_bytes());
    bus.write32(ch, 0x8000_8000u32.swap_bytes());
    assert_eq!(bus.ram[0x200E..0x2010], [0, 0], "nothing written yet");
    bus.write32(ch, 0x2000_2000u32.swap_bytes());
    let status = u16::from_le_bytes([bus.ram[0x200E], bus.ram[0x200F]]);
    assert!(
        status & 0x0400 != 0,
        "ACTIVE in the descriptor: {status:04X}"
    );
    assert_eq!(u16::from_le_bytes([bus.ram[0x200C], bus.ram[0x200D]]), 64);
    assert_eq!(bus.read32(ch + 4).swap_bytes() & 0x2000, 0, "FLUSH done");
}

/// A machine with every kind of thing a state holds: the AGP Rage 128, a
/// Voodoo5 (two chips), a SCSI card with a disk, a Rage 128 card and an
/// ATA disk.
fn machine_for_a_state() -> Sawtooth {
    use mac_devices::pci::Card;
    let mut m = Sawtooth::new(16);
    m.bus.attach_rage128();
    assert!(m.insert_pci_card("4", Card::by_name("voodoo5").unwrap()));
    let mut scsi = Card::by_name("scsi-53c875").unwrap();
    scsi.scsi()
        .unwrap()
        .targets
        .attach_disk(2, vec![0x5A; 64 * 512]);
    assert!(m.insert_pci_card("3", scsi));
    assert!(m.insert_pci_card("2", Card::by_name("rage128-pci").unwrap()));
    m.attach_disk(0, 0, vec![0x11; 64 * 512]);
    m
}

/// The Voodoo5 in slot 4.
fn voodoo5(m: &mut Sawtooth) -> &mut mac_devices::vsa100::Vsa100 {
    match m.pci_card("4") {
        Some(mac_devices::pci::Card::Vsa(c)) => c,
        _ => panic!("the Voodoo5"),
    }
}

/// The Rage 128 card in slot 2.
fn rage_card(m: &mut Sawtooth) -> &mut mac_devices::rage128_pci::Rage128Pci {
    match m.pci_card("2") {
        Some(mac_devices::pci::Card::Rage128(c)) => c,
        _ => panic!("the Rage 128 card"),
    }
}

/// A saved state brings back the 7400 with its AltiVec registers and
/// timers, RAM, the devices, the NVRAM in the flash, the AGP Rage 128's
/// memory, the cards in the slots with theirs (both of a Voodoo5's
/// chips) and the disks; loaded and saved again it is the same bytes.
#[test]
fn a_state_brings_back_the_processor_ram_devices_cards_and_disks() {
    use mac_devices::pci::PciCard;
    let mut m = machine_for_a_state();
    for (i, v) in m.cpu.vr.iter_mut().enumerate() {
        *v = 0x0123_4567_89AB_CDEF_0011_2233_4455_6677u128.rotate_left(i as u32);
    }
    m.cpu.vscr = 0x0001_0001;
    m.cpu.vrsave = 0xF0F0_0F0F;
    m.cpu.gpr[31] = 0xDEAD_BEEF;
    m.cpu.fpr[7] = 0x4009_21FB_5444_2D18;
    m.cpu.sprg = [1, 2, 3, 4];
    m.cpu.dbat[2] = [0x8000_1FFE, 0x8000_0012];
    m.cpu.tb = 0x12_3456_789A;
    m.cpu.dec = 0x0BAD_CAFE;
    m.cpu.pc = 0x0000_3000;
    m.bus.ram[0x1234] = 0x77;
    m.bus.keylargo.pmu.pram[9] = 0x42;
    let mut nvram = m.nvram_image();
    nvram[0x10] = 0xC3;
    assert!(m.load_nvram_image(&nvram));
    m.bus.rage.as_mut().unwrap().vram[0x40_0000] = 0x99;
    rage_card(&mut m).chip.vram[0x20_0000] = 0xB2;
    let vsa = voodoo5(&mut m);
    vsa.mem[0x12_3456] = 0xA1;
    // The second chip's memory, through its own window.
    let slave = vsa.slave().unwrap().mem.len();
    assert_eq!((vsa.mem.len(), slave), (32 << 20, 32 << 20), "64 MB in all");
    vsa.write(8 + 1, 0x65_4320, 0xC3C3_C3C3, !0, &mut []);
    assert_eq!(vsa.slave().unwrap().mem[0x65_4321], 0xC3);
    m.step_frame();
    let (tb, frames) = (m.cpu.tb, m.frames);

    let state = m.save_state();
    // On from there, and the disk and memories written.
    m.step_frame();
    m.cpu.vr[5] = 0;
    m.cpu.vrsave = 0;
    m.bus.ram[0x1234] = 0;
    m.bus.keylargo.ata[0].ata.drives[0]
        .as_mut()
        .unwrap()
        .image
        .as_mut()
        .unwrap()[700] = 0xEE;
    voodoo5(&mut m).mem[0x12_3456] = 0;
    assert_ne!(m.save_state(), state);

    m.load_state(&state).expect("its own state loads");
    assert_eq!(
        m.cpu.vr[5],
        0x0123_4567_89AB_CDEF_0011_2233_4455_6677u128.rotate_left(5)
    );
    assert_eq!((m.cpu.vscr, m.cpu.vrsave), (0x0001_0001, 0xF0F0_0F0F));
    assert_eq!((m.cpu.tb, m.frames), (tb, frames));
    assert_eq!(m.cpu.sprg, [1, 2, 3, 4]);
    assert_eq!(m.cpu.dbat[2], [0x8000_1FFE, 0x8000_0012]);
    assert_eq!(m.cpu.fpr[7], 0x4009_21FB_5444_2D18);
    assert_eq!(m.bus.ram[0x1234], 0x77);
    assert_eq!(m.bus.keylargo.pmu.pram[9], 0x42);
    assert_eq!(m.nvram_image()[0x10], 0xC3);
    assert_eq!(m.bus.rage.as_ref().unwrap().vram[0x40_0000], 0x99);
    let disk = m.bus.keylargo.ata[0].ata.drives[0].as_ref().unwrap();
    assert_eq!(disk.image.as_ref().unwrap()[700], 0x11);
    let vsa = voodoo5(&mut m);
    assert_eq!(vsa.mem[0x12_3456], 0xA1);
    assert_eq!(vsa.slave().unwrap().mem[0x65_4321], 0xC3);
    assert_eq!(rage_card(&mut m).chip.vram[0x20_0000], 0xB2);
    let scsi = m.pci_card("3").and_then(|c| c.scsi()).unwrap();
    assert_eq!(scsi.targets.disk_at(2).map(|d| d[100]), Some(0x5A));
    assert_eq!(m.save_state(), state, "the same bytes again");

    // Into another machine of the same kind, which then runs as the
    // first does.
    let mut other = machine_for_a_state();
    other
        .load_state(&state)
        .expect("loads into another machine");
    for _ in 0..3 {
        m.step_frame();
        other.step_frame();
    }
    assert_eq!((other.cpu.pc, other.cpu.tb), (m.cpu.pc, m.cpu.tb));
    assert!(other.save_state() == m.save_state(), "the two stay in step");
}

/// The Anubus Virtual Display in a state: its memory, its mode and
/// palette, and what its driver was told (open, the handler installed,
/// the saved configuration) come back, and the state saves to the same
/// bytes again.
#[test]
fn a_state_brings_back_the_anubus_display() {
    use mac_devices::anubus_gfx::{Mode, PixelFormat};
    use mac_devices::pci::Card;
    fn card(m: &mut Sawtooth) -> &mut mac_devices::anubus_gfx::AnubusGfx {
        match m.pci_card("4") {
            Some(Card::Anubus(c)) => c,
            _ => panic!("the card"),
        }
    }
    let mode = Mode {
        width: 1920,
        height: 1080,
        format: PixelFormat::Xrgb8888,
    };
    let mut m = Sawtooth::new(16);
    assert!(m.insert_pci_card("4", Card::by_name("anubus-gfx").unwrap()));
    let c = card(&mut m);
    assert!(c.start_at(2560, 1080));
    assert!(c.set_mode(mode));
    c.set_enabled(true);
    c.set_palette(7, 0x12_3456);
    c.vram[0x70_0000] = 0xA7;
    c.driver.open = true;
    c.driver.handler = true;
    c.set_vbl_enabled(true);
    m.step_frame();
    let blanks = card(&mut m).vbl_count();
    assert!(blanks > 0, "the card's blanks run with the machine");

    let state = m.save_state();
    m.step_frame();
    let c = card(&mut m);
    c.vram[0x70_0000] = 0;
    c.set_enabled(false);
    c.driver = Default::default();
    assert_ne!(m.save_state(), state);

    m.load_state(&state).expect("its own state loads");
    let c = card(&mut m);
    assert_eq!(c.vram[0x70_0000], 0xA7);
    assert_eq!((c.mode(), c.enabled()), (mode, true));
    assert_eq!(c.palette(7), 0x12_3456);
    assert_eq!(c.modes().last(), Some(&(2560, 1080)));
    assert!(c.driver.open && c.driver.handler && c.vbl_enabled());
    assert_eq!(c.driver.preferred, Some((11, 130)));
    assert_eq!(c.vbl_count(), blanks);
    assert_eq!(m.save_state(), state, "the same bytes again");

    // Into another machine with the card.
    let mut other = Sawtooth::new(16);
    assert!(other.insert_pci_card("4", Card::by_name("anubus-gfx").unwrap()));
    other
        .load_state(&state)
        .expect("loads into another machine");
    assert_eq!(card(&mut other).mode(), mode);
    assert!(other.save_state() == state);
}

/// The Anubus Virtual Display's 3D engine in a state: the picture it
/// shows, its registers and its counters come back in this machine and
/// in another, and the state saves to the same bytes again.
#[test]
fn a_state_brings_back_the_anubus_displays_3d_engine() {
    use mac_devices::pci::{Card, PciCard};
    use mac_devices::voodoo2::reg;
    fn card(m: &mut Sawtooth) -> &mut mac_devices::anubus_gfx::AnubusGfx {
        match m.pci_card("4") {
            Some(Card::Anubus(c)) => c,
            _ => panic!("the card"),
        }
    }
    fn with_3d() -> Sawtooth {
        let mut m = Sawtooth::new(16);
        let mut c = Card::by_name("anubus-gfx").unwrap();
        let Card::Anubus(a) = &mut c else {
            panic!("the card");
        };
        a.set_3d(true);
        assert!(m.insert_pci_card("4", c));
        m
    }
    let w = |m: &mut Sawtooth, i: usize, v: u32| {
        card(m).write(8, (i * 4) as u32, v, !0, &mut []);
    };
    let mut m = with_3d();
    let c = card(&mut m);
    c.set_enabled(true);
    c.function_mut(1).expect("the 3D function").write(0x40, 1);
    w(&mut m, reg::FBI_INIT0, 1);
    w(&mut m, reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
    w(&mut m, reg::CLIP_LEFT_RIGHT, 640);
    w(&mut m, reg::CLIP_LOWY_HIGHY, 480);
    w(&mut m, reg::COLOR1, 0x0000_FF00);
    w(&mut m, reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
    w(&mut m, reg::FASTFILL_CMD, 0);
    w(&mut m, reg::SWAPBUFFER_CMD, 1);
    m.step_frame();
    let mut shown = Vec::new();
    let slots = |m: &Sawtooth, out: &mut Vec<u32>| m.bus.bridges[1].slots.passthrough(out);
    assert_eq!(slots(&m, &mut shown), Some((640, 480)));
    assert_eq!(shown[640 * 240 + 320], 0x00_FF00);

    m.sync_rasterisers();
    let state = m.save_state();
    // On: blue, and the video off.
    w(&mut m, reg::COLOR1, 0x0000_00FF);
    w(&mut m, reg::FASTFILL_CMD, 0);
    w(&mut m, reg::SWAPBUFFER_CMD, 1);
    w(&mut m, reg::FBI_INIT0, 0);
    assert_eq!(slots(&m, &mut Vec::new()), None);
    assert_ne!(m.save_state(), state);

    m.load_state(&state).expect("its own state loads");
    let mut back = Vec::new();
    assert_eq!(slots(&m, &mut back), Some((640, 480)));
    assert!(back == shown, "the picture as it was saved");
    let e = card(&mut m).engine().expect("the engine");
    assert_eq!((e.fills, e.swaps), (1, 1));
    assert_eq!(e.reg_value(reg::COLOR1), 0x0000_FF00);
    assert!(m.save_state() == state, "the same bytes again");

    // Into another machine with the card and its engine.
    let mut other = with_3d();
    other
        .load_state(&state)
        .expect("loads into another machine");
    assert_eq!(slots(&other, &mut back), Some((640, 480)));
    assert!(back == shown);
    assert!(other.save_state() == state);
}

/// A state that is not this machine's is refused with the reason, and
/// the machine is left as it was.
#[test]
fn a_state_of_another_machine_or_rom_or_a_damaged_one_is_refused() {
    let mut m = Sawtooth::new(16);
    m.bus.ram[5] = 9;
    let state = m.save_state();
    let before = m.save_state();
    let refused = |m: &mut Sawtooth, data: &[u8]| m.load_state(data).expect_err("refused");
    assert!(refused(&mut m, &[]).contains("not a save state"));
    assert!(refused(&mut m, b"G3BEIGEB........").contains("Power Macintosh G3"));
    assert!(refused(&mut m, b"G4SAWTH0........").contains("state format 0"));
    // Format 1 was this machine's until the Anubus display's 3D engine,
    // format 2 until the FireWire controller, format 3 until the OpenPIC's
    // latched edges, format 4 until the sound cell's Burgundy fields: such
    // a state is refused by its header, whatever follows it.
    for old in *b"1234" {
        let mut legacy = state.clone();
        legacy[7] = old;
        let e = refused(&mut m, &legacy);
        let format = format!("state format {}", char::from(old));
        assert!(e.contains("another version") && e.contains(&format), "{e}");
        assert!(e.contains("reads format 5"), "{e}");
    }
    assert!(refused(&mut m, &state[..10]).contains("cut short"));
    assert!(refused(&mut m, &state[..state.len() / 2]).contains("does not load"));
    // Another ROM: any byte outside the NVRAM blocks.
    let mut other = Sawtooth::new(16);
    let mut rom = vec![0u8; ROM_SIZE];
    rom[0x100] = 1;
    assert!(other.load_rom_exact(&rom));
    assert!(refused(&mut other, &state).contains("different ROM"));
    assert!(m.save_state() == before, "nothing changed");
    // The NVRAM blocks are the state's, not the ROM's.
    let mut nvram = m.nvram_image();
    nvram[3] ^= 0xFF;
    assert!(m.load_nvram_image(&nvram));
    m.load_state(&state)
        .expect("the NVRAM does not tie the state");
    assert!(m.save_state() == before);
}

/// The devices are brought up to date every 10 device cycles only while
/// a byte moves between the Mac and the PMU (TREQ held, or TACK not yet
/// released); every 80 the rest of the time.
#[test]
fn the_devices_are_stepped_finely_only_while_the_pmu_talks() {
    let mut m = Sawtooth::new(16);
    m.set_mips(100);
    let via = |m: &mut Sawtooth, reg: u8, v: u8| m.bus.keylargo.via.write(reg, v);
    via(&mut m, 2, TREQ);
    via(&mut m, 0, TREQ);
    assert_eq!(m.slice(), 1000, "idle: 80 cycles at 100 MIPS");
    // The Mac sends a byte: TREQ low.
    via(&mut m, 11, 0x1C);
    via(&mut m, 10, 0x38); // READ_RTC
    via(&mut m, 0, 0);
    assert_eq!(m.slice(), 125, "TREQ held: 10 cycles");
    m.bus.advance(4 * 125);
    assert_eq!(m.bus.keylargo.via.pb_pins() & TACK, 0, "the PMU answered");
    assert_eq!(m.slice(), 125);
    // TREQ released; fine until the PMU has let go of TACK.
    via(&mut m, 0, TREQ);
    assert_eq!(m.slice(), 125, "TACK still low");
    m.bus.advance(125);
    assert_eq!(m.bus.keylargo.via.pb_pins() & TACK, TACK);
    assert_eq!(m.slice(), 1000);
    // The step follows the instruction rate, within its bounds.
    m.set_mips(300);
    assert_eq!(m.slice(), 3000);
    m.set_mips(1000);
    assert_eq!(m.slice(), 4096);
}

/// A slot card's window is remembered from one access to the next, and
/// forgotten when a configuration register is written: the card answers
/// where its base address register says, not where it was.
#[test]
fn a_slot_cards_window_is_remembered_until_a_configuration_write() {
    use mac_devices::pci::Card;
    let mut m = Sawtooth::new(16);
    assert!(m.insert_pci_card("4", Card::by_name("usb").unwrap()));
    let bus = &mut m.bus;
    let dev = 0x1A;
    config_write(bus, 1, dev, 0x10, 0x9000_0000);
    assert!(bus.slot_window.is_none());
    // HcRevision, then HcHCCA written and read back, at the window.
    assert_eq!(bus.read32(0x9000_0000).swap_bytes() & 0xFF, 0x10);
    let w = bus.slot_window.expect("remembered");
    assert!(w.holds(0x9000_0018, 4) && !w.holds(0x9000_1000, 1));
    bus.write32(0x9000_0018, 0x0000_8000u32.swap_bytes());
    assert_eq!(bus.read32(0x9000_0018).swap_bytes(), 0x8000);
    assert_eq!(bus.slot_window, Some(w));
    // An address of another device in between leaves it.
    bus.read32(UNI_N_BASE);
    assert_eq!(bus.slot_window, Some(w));
    // The register moves: the old address is no card's, the new one is
    // this card's, with what was written.
    config_write(bus, 1, dev, 0x10, 0x9400_0000);
    assert!(
        bus.slot_window.is_none(),
        "dropped by the configuration write"
    );
    bus.write32(0x9000_0018, 0x0001_0000u32.swap_bytes());
    assert!(bus.slot_window.is_none());
    assert_eq!(bus.read32(0x9400_0018).swap_bytes(), 0x8000);
    bus.write32(0x9400_0018, 0x0002_0000u32.swap_bytes());
    assert_eq!(bus.read32(0x9400_0018).swap_bytes(), 0x2_0000);
    // A store that would run past the window's end is looked up afresh.
    let w = bus.slot_window.expect("remembered");
    assert!(w.holds(0x9400_0FFC, 4) && !w.holds(0x9400_0FFE, 4));
    // Each run starts without it (cards change between runs).
    m.bus.rom[0xF_FFFC..0x10_0000].copy_from_slice(&0x4800_0000u32.to_be_bytes());
    m.run(1);
    assert!(m.bus.slot_window.is_none());
}

/// An external interrupt the guest has acknowledged is not taken again on
/// the strength of the line as it was at the last device update.
#[test]
fn the_interrupt_line_is_asked_of_the_openpic_when_the_interrupt_is_taken() {
    let mut bus = G4Bus::new(16);
    let m = &mut bus.keylargo.mpic;
    m.write(0x10000 + 0x20 * 3, 5 << 16 | 0x33);
    m.write(0x20080, 0);
    m.set_source(3, true);
    assert!(bus.external_interrupt());
    assert_eq!(bus.keylargo.mpic.read(0x200A0), 0x33, "acknowledged");
    assert!(!bus.external_interrupt(), "in service: the line is down");
}

/// Mac OS X's arrow as the WindowServer draws it at 256 colours (black,
/// white outline), found by its tip; the nearest of two to where it was
/// last; clipped at the screen's left edge; a black square is not one.
#[test]
fn the_arrow_drawn_into_the_frame_is_found_by_its_tip() {
    let (w, h) = (64u32, 48u32);
    let mut px = vec![0x00FF_FFFFu32; (w * h) as usize];
    let arrow = |px: &mut [u32], tx: usize, ty: usize| {
        for k in 0..10 {
            for j in 0..=k.min(7) {
                px[(ty + k) * w as usize + tx + j] = 0;
            }
        }
    };
    // A black square (an icon's dark part) first: not an arrow.
    for y in 2..12 {
        for x in 40..52 {
            px[y * w as usize + x] = 0;
        }
    }
    assert_eq!(find_arrow(w, h, &px, None), None);
    arrow(&mut px, 10, 5);
    assert_eq!(find_arrow(w, h, &px, None), Some((10, 5)));
    arrow(&mut px, 30, 30);
    assert_eq!(find_arrow(w, h, &px, Some((28, 31))), Some((30, 30)));
    assert_eq!(find_arrow(w, h, &px, Some((0, 0))), Some((10, 5)));
    let mut edge = vec![0x00FF_FFFFu32; (w * h) as usize];
    arrow(&mut edge, 0, 0);
    assert_eq!(find_arrow(w, h, &edge, None), Some((0, 0)));
}

/// 1, 1.5 and 2 GB: RAM from 0 to just under the device windows, one SPD
/// per 512 MB DIMM on UniNorth's I2C, and a `G4SAWTH5` state that brings
/// the top of memory back. (Each state holds the whole RAM, so this runs
/// only in a release build.)
#[test]
fn one_to_two_gigabytes_are_mapped_described_and_saved() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (a 2 GB state; run with --release)");
        return;
    }
    for mb in [1024usize, 1536, 2048] {
        let mut m = Sawtooth::new(mb);
        assert_eq!(m.bus.ram.len(), mb << 20);
        let top = (mb << 20) as u32 - 4;
        m.bus.write32(top, 0xDEAD_BEEF);
        assert_eq!(m.bus.read32(top), 0xDEAD_BEEF);
        assert!(!m.bus.is_device(top), "{mb} MB: the top word is RAM");
        assert!(
            m.bus.is_device(0x8000_0000),
            "the device windows start above"
        );
        let slots: Vec<u8> = (0x50..=0x53u8)
            .filter(|a| m.bus.uni_n_i2c.devices.contains_key(&(0, *a)))
            .collect();
        assert_eq!(slots.len(), mb / 512, "{mb} MB: {slots:x?}");
        let state = m.save_state();
        drop(m);
        let mut back = Sawtooth::new(128);
        back.load_state(&state).expect("the state loads");
        drop(state);
        assert_eq!(back.bus.ram.len(), mb << 20);
        assert_eq!(back.bus.read32(top), 0xDEAD_BEEF, "{mb} MB");
    }
    // More than the board takes is cut to 2 GB.
    assert_eq!(G4Bus::new(4096).ram.len(), MAX_RAM_MB << 20);
}
