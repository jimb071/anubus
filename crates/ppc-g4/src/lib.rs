//! Power Macintosh G4 (AGP Graphics, "Sawtooth", `PowerMac3,1`): a
//! PowerPC 7400 with AltiVec on Apple's UniNorth host bridge and the
//! KeyLargo I/O controller, started by Apple's own Open Firmware 4.2.8f1
//! boot ROM.
//!
//! Physical map: RAM from 0; the AGP bridge at `0xF000_0000` (config
//! `0xF080_0000`/`0xF0C0_0000`), the PCI bridge with KeyLargo and USB at
//! `0xF200_0000`, the internal bridge (FireWire, GMAC) at `0xF400_0000`,
//! UniNorth's registers at `0xF800_0000`, the boot ROM (flash) at
//! `0xFFF0_0000`. KeyLargo answers at its base address register.

use mac_devices::pci::{Card, PciFunction, SlotInfo};
use ppc_core::{Bus, Cpu, CpuModel};

pub mod ata;
pub mod firewire;
pub mod flash;
pub mod gmac;
pub mod i2c;
pub mod keylargo;
pub mod mpic;
pub mod nvram;
pub mod pci;
pub mod pmu;
pub mod presets;
pub mod state;

use pci::PciHost;

// The USB controller and devices are shared with the G3's PCI USB card;
// the old paths keep working.
pub use mac_devices::{hid, ohci, r128_engine, rage128};

/// Where the 1 MB boot ROM (flash) sits.
pub const ROM_BASE: u32 = 0xFFF0_0000;
/// The flash answers, repeated every 1 MB, from here to the top: the Mac
/// OS reads the NVRAM at `0xFF00_4000`, Open Firmware at `0xFFF0_4000`.
pub const ROM_WINDOW: u32 = 0xFF00_0000;
pub const ROM_SIZE: usize = 0x10_0000;
/// UniNorth's register block.
pub const UNI_N_BASE: u32 = 0xF800_0000;
pub const UNI_N_SIZE: u32 = 0x1_0000;
/// The lowest UniNorth revision (the version register at offset 0) on
/// which Open Firmware 4.2.8f1 uses the FireWire cell: 1.0.10.
pub const UNI_N_REV_FIREWIRE: u8 = 7;
/// UniNorth's I2C cell.
pub const UNI_N_I2C: u32 = 0xF800_1000;
/// The three host bridges: AGP, PCI, internal PCI.
pub const BRIDGE_BASE: [u32; 3] = [0xF000_0000, 0xF200_0000, 0xF400_0000];

/// Where the processor sees the PCI bus's (`/pci@f2000000`) I/O space.
pub const PCI_IO_BASE: u32 = 0xF200_0000;
/// KeyLargo's register window.
pub const KEYLARGO_SIZE: u32 = keylargo::SIZE as u32;
/// PCI devices on the PCI bridge.
pub const DEV_HOST: u8 = 11;
pub const DEV_KEYLARGO: u8 = 0x17;
pub const DEV_USB: [u8; 2] = [0x18, 0x19];
/// The Rage 128 Pro's device number on the AGP bus.
pub const DEV_RAGE: u8 = 0x10;
/// The GMAC Ethernet controller (`106B:0021`) on UniNorth's internal PCI
/// bus (bridge 2), where Linux finds it on a Sawtooth (`ethernet@f`).
pub const DEV_GMAC: u8 = 0x0F;
/// UniNorth's FireWire controller (`106B:0018`) on the internal PCI bus:
/// device 14, the one Open Firmware's `built-in-names` calls `FireWire`.
pub const DEV_FIREWIRE: u8 = 0x0E;
/// OpenPIC sources of the two USB controllers (Linux's Core99 numbers;
/// not yet read from the device tree).
pub const USB_IRQ: [u32; 2] = [0x1B, 0x1C];

/// The PCI slots on the PCI bridge (`/pci@f2000000`): the device numbers
/// that have entries of their own in the bus's `interrupt-map` (with the
/// OpenPIC sources there), besides KeyLargo and USB. Open Firmware
/// 4.2.8f1 gives this board no `slot-names` for the bus, so it probes
/// these devices only with the `nvramrc` [`nvram::PROBE_SCRIPT`]
/// (see [`Sawtooth::sync_slot_probe`]). Which device is which connector
/// on a real board was not checked: the names follow the device numbers.
pub const PCI_SLOTS: [SlotInfo; 3] = [
    SlotInfo {
        name: "2",
        dev: 0x12,
        irq: 0x34,
    },
    SlotInfo {
        name: "3",
        dev: 0x13,
        irq: 0x35,
    },
    SlotInfo {
        name: "4",
        dev: 0x1A,
        irq: 0x3A,
    },
];

/// Open Firmware's default `boot-device`: the blessed folder's `tbxi` file on
/// the internal ATA disk.
pub const BOOT_HD: &str = r"hd:,\\:tbxi";
/// The same on the CD-ROM drive.
pub const BOOT_CD: &str = r"cd:,\\:tbxi";

/// Open Firmware's path to the start-up file on the disk at SCSI `id` of a
/// SCSI card in PCI slot `slot` (`2`, `3`, `4`), for `boot-device`. The
/// card and disk nodes go by their unit addresses alone
/// (`/pci@f2000000/@13/@0`), which Open Firmware resolves whatever names a
/// card's FCode gives them (ATTO's: `ATTO,ExpressPCIPro`, `sd`); `None`
/// for another slot.
pub fn scsi_card_boot_path(slot: &str, id: u8) -> Option<String> {
    let s = PCI_SLOTS.iter().find(|s| s.name == slot)?;
    Some(format!(r"/pci@f2000000/@{:x}/@{id:x}:,\\:tbxi", s.dev))
}

enum RageWindow {
    Fb(u32),
    Mmio(u32),
    /// The card's expansion ROM (the Radeon 7500's, made here).
    Rom(u32),
}

/// One device access (for the runner's logs).
#[derive(Clone, Copy, Debug)]
pub struct Access {
    pub pa: u32,
    pub value: u32,
    pub size: u8,
    pub write: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct G4Bus {
    pub ram: Vec<u8>,
    /// The boot ROM's flash, with the NVRAM blocks in it. Not part of a
    /// saved state: [`Sawtooth::save_state`] keeps the NVRAM blocks and a
    /// checksum of the rest.
    #[serde(skip)]
    pub rom: Vec<u8>,
    /// UniNorth's own registers (big-endian words).
    pub uni_n: Vec<u8>,
    /// UniNorth's I2C cell at `0xF800_1000` (the DIMMs' SPD EEPROMs).
    pub uni_n_i2c: i2c::Keywest,
    /// AGP, PCI and internal PCI bridges.
    pub bridges: [PciHost; 3],
    /// The slot card window the last slot access fell in: a card's
    /// registers and memory are written in long runs (a 3D card's command
    /// FIFO takes millions of stores a second), and each would otherwise
    /// pass every built-in device's window first. Dropped whenever a
    /// configuration register is written through a bridge and at the
    /// start of every [`Sawtooth::run`] (what changes the cards from
    /// outside happens between runs).
    #[serde(skip)]
    slot_window: Option<mac_devices::pci::Window>,
    pub keylargo: keylargo::KeyLargo,
    /// KeyLargo's two OHCI USB controllers (PCI devices `0x18`, `0x19`).
    pub usb: [ohci::Ohci; 2],
    /// The ATI Rage 128 Pro on the AGP bus (device `0x10`); `None`: no
    /// display (Open Firmware then uses the serial port).
    pub rage: Option<rage128::Rage128>,
    /// The PCI device ID the Rage 128 was attached as (kept over a reset);
    /// [`rage128::radeon::DEVICE`] for the Radeon 7500.
    pub rage_device: Option<u16>,
    /// The AGP card's expansion ROM (the Radeon 7500's, made from the
    /// monitor's EDID the first time Open Firmware reads it).
    #[serde(skip)]
    pub agp_rom: Option<Vec<u8>>,
    /// The GMAC Ethernet controller on the internal PCI bus (device
    /// `0x0F`); `None`: not attached.
    pub gmac: Option<gmac::Gmac>,
    /// The FireWire controller on the internal PCI bus (device
    /// [`DEV_FIREWIRE`]), when attached.
    pub firewire: Option<firewire::Firewire>,
    /// Device cycles (7.8336 MHz) owed to the devices.
    dev_accum: u64,
    /// Processor instructions per guest second, in millions.
    pub mips: u32,
    /// Device accesses, when `log_io` is on (the first 1,000,000).
    #[serde(skip)]
    pub log: Vec<Access>,
    #[serde(skip)]
    pub log_io: bool,
    /// Accesses nothing answered.
    #[serde(skip)]
    pub unmapped: Vec<Access>,
    /// Writes to the boot ROM (flash commands), the first 4096.
    #[serde(skip)]
    pub rom_writes: Vec<Access>,
    /// The flash's command state for its NVRAM blocks.
    pub flash: flash::Flash,
}

/// UniNorth's AGP bridge (`106B:0020`, device `0x0B` of the AGP bus) as
/// AGP software sees it: an AGP capability, and the GART, registers of its
/// configuration space (the layout Linux's `uninorth-agp` driver uses):
/// - `0x8C` (`GART_BASE`): the page table's address (bits 31-12) and the
///   aperture's size in 4 MB units (bits 11-0);
/// - `0x90` (`AGP_BASE`): where the aperture is on the bus;
/// - `0x94` (`GART_CTRL`): bit 8 enables translation, bit 0 invalidates
///   (no TLB is kept, so nothing to do), bit 16 resets the 2x logic;
/// - `0x98`: status, bit 0 set when the AGP logic is idle.
///
/// A table entry is a little-endian page address with bit 0 set when
/// valid. A bus address in the aperture becomes the page's address plus
/// its offset; outside it, or with translation off, it stays as it is.
/// The capability and these registers are there with the Radeon (the
/// Rage 128 has no AGP capability and its drivers use its own GART).
pub mod agp {
    use mac_devices::pci::PciFunction;

    pub const GART_BASE: u8 = 0x8C;
    pub const AGP_BASE: u8 = 0x90;
    pub const GART_CTRL: u8 = 0x94;
    pub const GART_ENABLE: u32 = 1 << 8;
    /// The bridge's internal status: bit 0 is set when its AGP logic is
    /// idle, which Mac OS X's `AppleMacRiscAGP` waits for before changing
    /// `GART_CTRL` (nothing here is ever busy).
    pub const STATUS: u8 = 0x98;
    pub const IDLE: u32 = 1;
    /// Where the bridge's capability is.
    pub const HOST_CAP: u8 = 0x80;
    /// The bridge's AGP status: 8 requests, sideband addressing, 2x and 1x
    /// (the Sawtooth's AGP is 2x).
    pub const HOST_STATUS: u32 = 0x0700_0203;
    /// The Radeon's: 32 requests, sideband addressing, fast writes, 4x,
    /// 2x and 1x.
    pub const RADEON_STATUS: u32 = 0x1F00_0217;
    /// `AGP_COMMAND`'s bits software sets: request depth (31-24),
    /// sideband addressing (9), AGP enable (8), fast writes (4), rate (2-0).
    pub const COMMAND_BITS: u32 = 0xFF00_0317;

    /// An AGP 2.0 capability at `at` (no next one), with `status`.
    pub fn add_capability(f: &mut PciFunction, at: u8, status: u32) {
        f.set_read_only(at, u32::MAX, 0x0020_0002);
        f.set_read_only(at + 4, u32::MAX, status);
        f.set_read_only(at + 8, !COMMAND_BITS, 0);
    }

    /// The bus address AGP address `a` becomes through the GART whose
    /// registers are `(GART_BASE, AGP_BASE, GART_CTRL)`; `entry` reads a
    /// little-endian word of the table.
    pub fn translate(
        (gart, base, ctrl): (u32, u32, u32),
        a: u32,
        entry: impl FnOnce(u32) -> u32,
    ) -> u32 {
        let size = (gart & 0xFFF) << 22;
        let off = a.wrapping_sub(base);
        if ctrl & GART_ENABLE == 0 || off >= size {
            return a;
        }
        let e = entry((gart & !0xFFF).wrapping_add((off >> 12) * 4));
        if e & 1 == 0 {
            return a;
        }
        (e & !0xFFF) | (a & 0xFFF)
    }
}

/// The AGP card's bus master: system memory, and AGP addresses through
/// UniNorth's GART ([`agp`]).
struct AgpMaster<'a> {
    ram: &'a mut [u8],
    gart: (u32, u32, u32),
}

impl mac_devices::radeon_cp::BusMaster for AgpMaster<'_> {
    fn read32(&mut self, addr: u32) -> u32 {
        let i = addr as usize;
        self.ram
            .get(i..i + 4)
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn write32(&mut self, addr: u32, v: u32) {
        let i = addr as usize;
        if let Some(b) = self.ram.get_mut(i..i + 4) {
            b.copy_from_slice(&v.to_le_bytes());
        }
    }

    fn agp(&mut self, addr: u32) -> u32 {
        let ram = &*self.ram;
        agp::translate(self.gart, addr, |pa| {
            let i = pa as usize;
            ram.get(i..i + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        })
    }
}

/// The most RAM a Sawtooth takes: four 512 MB DIMMs, 0 to `0x7FFF_FFFF`.
pub const MAX_RAM_MB: usize = 2048;

impl G4Bus {
    pub fn new(ram_mb: usize) -> G4Bus {
        let mut bridges = [PciHost::new(), PciHost::new(), PciHost::new()];
        let ids = [0x0020u16, 0x001F, 0x001E];
        for (b, id) in bridges.iter_mut().zip(ids) {
            b.add(DEV_HOST, 0, PciFunction::new(0x106B, id, 0x06_0000, 0));
        }
        let mut kl = PciFunction::new(0x106B, 0x0022, 0xFF_0000, 0);
        kl.set_bar(0, KEYLARGO_SIZE, 0);
        bridges[1].add(DEV_KEYLARGO, 0, kl);
        // The PCI bus's I/O space, for cards with I/O registers (the
        // VSA-100's VGA ports): `/pci@f2000000`'s first 8 MB.
        bridges[1].slots.io_base = Some(PCI_IO_BASE);
        for dev in DEV_USB {
            let mut usb = PciFunction::new(0x106B, 0x0019, 0x0C_0310, 0);
            usb.set_bar(0, 0x1000, 0);
            // INTA#: Open Firmware gives the node an `interrupts` property
            // (from the bus's interrupt-map: 0x1B, 0x1C) only for a function
            // with an interrupt pin, and the Mac OS's OHCI driver needs it.
            usb.set_interrupt_pin(1);
            bridges[1].add(dev, 0, usb);
        }
        let mut uni_n_i2c = i2c::Keywest::new();
        for (addr, mb) in i2c::dimms(ram_mb as u32) {
            uni_n_i2c.devices.insert((0, addr), i2c::spd_pc133(mb));
        }
        uni_n_i2c.devices.insert((0, 0x56), i2c::cpu_card_eeprom());
        G4Bus {
            slot_window: None,
            uni_n_i2c,
            // At most the board's 2 GB: RAM from 0 up to the PCI and
            // device windows at `0x8000_0000`.
            ram: vec![0; ram_mb.min(MAX_RAM_MB) << 20],
            rom: vec![0xFF; ROM_SIZE],
            uni_n: vec![0; UNI_N_SIZE as usize],
            bridges,
            keylargo: keylargo::KeyLargo::new(),
            usb: [ohci::Ohci::new(), ohci::Ohci::new()],
            rage: None,
            rage_device: None,
            agp_rom: None,
            gmac: None,
            firewire: None,
            dev_accum: 0,
            mips: 400,
            log: Vec::new(),
            log_io: false,
            unmapped: Vec::new(),
            rom_writes: Vec::new(),
            flash: flash::Flash::new(),
        }
    }

    /// A ROM byte as a read sees it (the NVRAM blocks answer through the
    /// flash's command state).
    fn rom_byte(&self, o: usize) -> u8 {
        if flash::Flash::covers(o) {
            self.flash.read(&self.rom, o)
        } else {
            self.rom[o]
        }
    }

    fn rom_write(&mut self, pa: u32, value: u32, size: u8) {
        for k in 0..u32::from(size) {
            let o = (pa.wrapping_add(k) & (ROM_SIZE as u32 - 1)) as usize;
            if flash::Flash::covers(o) {
                let b = (value >> (8 * (u32::from(size) - 1 - k))) as u8;
                self.flash.write(&mut self.rom, o, b);
            }
        }
        if self.rom_writes.len() < 4096 {
            self.rom_writes.push(Access {
                pa,
                value,
                size,
                write: true,
            });
        }
    }

    /// KeyLargo's base address (its BAR 0; 0 while unassigned).
    pub fn keylargo_base(&mut self) -> u32 {
        self.bridges[1].bar(DEV_KEYLARGO, 0, 0)
    }

    fn record(&mut self, pa: u32, value: u32, size: u8, write: bool, known: bool) {
        let a = Access {
            pa,
            value,
            size,
            write,
        };
        if self.log_io && self.log.len() < 1_000_000 {
            self.log.push(a);
        }
        if !known && self.unmapped.len() < 4096 {
            self.unmapped.push(a);
        }
    }

    /// A bridge's configuration window: (bridge, data window?, offset).
    fn bridge_window(pa: u32) -> Option<(usize, bool, u32)> {
        let i = BRIDGE_BASE.iter().position(|&b| pa >> 24 == b >> 24)?;
        match pa & 0x00FF_FFFF {
            o @ 0x80_0000..=0x80_0003 => Some((i, false, o & 3)),
            o @ 0xC0_0000..=0xC0_0007 => Some((i, true, o & 3)),
            _ => None,
        }
    }

    /// Device read of `size` bytes (1, 2 or 4) as a big-endian value.
    fn dev_read(&mut self, pa: u32, size: u8) -> u32 {
        let (v, known) = self.dev_read_inner(pa, size);
        self.record(pa, v, size, false, known);
        v
    }

    fn dev_read_inner(&mut self, pa: u32, size: u8) -> (u32, bool) {
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, size)) {
            return (self.bridges[1].slots.read_in(w, pa, size), true);
        }
        if let Some((i, data, o)) = Self::bridge_window(pa) {
            let le = if data {
                self.bridges[i].read_data()
            } else {
                self.bridges[i].addr
            };
            return (extract_le(le, o, size), true);
        }
        if (UNI_N_I2C..UNI_N_I2C + 0x100).contains(&pa) {
            let v = self.uni_n_i2c.read(i2c::Keywest::reg_of(pa - UNI_N_I2C));
            return (u32::from(v), true);
        }
        if (UNI_N_BASE..UNI_N_BASE + UNI_N_SIZE).contains(&pa) {
            let o = (pa - UNI_N_BASE) as usize;
            return (be(&self.uni_n, o, size), true);
        }
        let kl = self.keylargo_base();
        if kl != 0 && (kl..kl + KEYLARGO_SIZE).contains(&pa) {
            return (self.keylargo.read(pa - kl, size, &mut self.ram), true);
        }
        if let Some((n, o)) = self.usb_window(pa) {
            let le = self.usb[n].read(o & !3);
            return (extract_le(le, o & 3, size), true);
        }
        if let Some(o) = self.gmac_window(pa) {
            let le = self.gmac.as_mut().expect("window").read(o & !3);
            return (extract_le(le, o & 3, size), true);
        }
        if let Some(o) = self.firewire_window(pa) {
            let le = self.firewire.as_mut().expect("window").read(o & !3);
            return (extract_le(le, o & 3, size), true);
        }
        match self.rage_window(pa) {
            Some(RageWindow::Fb(o)) => {
                return (self.rage.as_mut().expect("window").fb_read(o, size), true);
            }
            Some(RageWindow::Mmio(o)) => {
                let radeon = self.rage.as_ref().is_some_and(|r| r.is_radeon());
                let le = if radeon && (0xF00..0x1000).contains(&(o & 0xFFFF)) {
                    self.agp_config_read(o & 0xFF)
                } else {
                    self.rage.as_mut().expect("window").read(o & !3)
                };
                return (extract_le(le, o & 3, size), true);
            }
            Some(RageWindow::Rom(o)) => return (self.agp_rom_read(o, size), true),
            None => {}
        }
        if let Some(w) = self.bridges[1].slots.window(pa) {
            if w.holds(pa, size) {
                self.slot_window = Some(w);
            }
            return (self.bridges[1].slots.read_in(w, pa, size), true);
        }
        (ones(size), false)
    }

    /// Device write of `size` bytes (1, 2 or 4) given as a big-endian value.
    fn dev_write(&mut self, pa: u32, v: u32, size: u8) {
        let known = self.dev_write_inner(pa, v, size);
        self.record(pa, v, size, true, known);
    }

    fn dev_write_inner(&mut self, pa: u32, v: u32, size: u8) -> bool {
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, size)) {
            self.bridges[1]
                .slots
                .write_in(w, pa, v, size, &mut self.ram);
            return true;
        }
        if let Some((i, data, o)) = Self::bridge_window(pa) {
            let (le, mask) = insert_le(v, o, size);
            if data {
                self.slot_window = None;
                self.bridges[i].write_data(le, mask);
                // (A BAR may have moved: the frame buffer's direct path
                // must not use the old window.)
                self.rage_window(pa);
            } else {
                let a = &mut self.bridges[i].addr;
                *a = (*a & !mask) | (le & mask);
            }
            return true;
        }
        if (UNI_N_I2C..UNI_N_I2C + 0x100).contains(&pa) {
            self.uni_n_i2c
                .write(i2c::Keywest::reg_of(pa - UNI_N_I2C), v as u8);
            return true;
        }
        if (UNI_N_BASE..UNI_N_BASE + UNI_N_SIZE).contains(&pa) {
            let o = (pa - UNI_N_BASE) as usize;
            // (The version register at offset 0 is read-only.)
            if o >= 4 {
                put_be(&mut self.uni_n, o, v, size);
            }
            return true;
        }
        let kl = self.keylargo_base();
        if kl != 0 && (kl..kl + KEYLARGO_SIZE).contains(&pa) {
            let rom = Some((ROM_BASE, &self.rom[..]));
            // The sound program's LOAD_QUAD/STORE_QUAD reach the DAVBus
            // cell at KeyLargo's address, wherever it was placed.
            self.keylargo.screamer.quad_base = Some(kl + keylargo::SOUND_BASE);
            self.keylargo.write(pa - kl, v, size, &mut self.ram, rom);
            return true;
        }
        match self.rage_window(pa) {
            Some(RageWindow::Fb(o)) => {
                self.rage.as_mut().expect("window").fb_write(o, v, size);
                return true;
            }
            Some(RageWindow::Mmio(o)) => {
                let (le, mask) = insert_le(v, o & 3, size);
                let radeon = self.rage.as_ref().is_some_and(|r| r.is_radeon());
                if radeon && (0xF00..0x1000).contains(&(o & 0xFFFF)) {
                    // The configuration space through the registers.
                    let reg = o & 0xFC;
                    if let Some(f) = self.bridges[0].function(DEV_RAGE, 0) {
                        let old = f.read(reg);
                        f.write(reg, (old & !mask) | (le & mask));
                    }
                    return true;
                }
                self.rage.as_mut().expect("window").write(o & !3, le, mask);
                self.rage_indirect_buffers();
                return true;
            }
            // (The ROM is read-only.)
            Some(RageWindow::Rom(_)) => return true,
            None => {}
        }
        if let Some((n, o)) = self.usb_window(pa) {
            let (le, mask) = insert_le(v, o & 3, size);
            self.usb[n].write_masked(o, le, mask);
            return true;
        }
        if let Some(o) = self.gmac_window(pa) {
            let g = self.gmac.as_mut().expect("window");
            let (le, mask) = insert_le(v, o & 3, size);
            // (A narrower store merges into the register as it reads now,
            // without the read's side effects for the status registers.)
            let merged = if mask == u32::MAX {
                le
            } else {
                (g.peek(o & !3) & !mask) | (le & mask)
            };
            g.write(o & !3, merged, &mut self.ram);
            return true;
        }
        if let Some(o) = self.firewire_window(pa) {
            let (le, mask) = insert_le(v, o & 3, size);
            let f = self.firewire.as_mut().expect("window");
            f.write_masked(o & !3, le, mask, &mut self.ram);
            return true;
        }
        let Some(w) = self.bridges[1].slots.window(pa) else {
            return false;
        };
        if w.holds(pa, size) {
            self.slot_window = Some(w);
        }
        self.bridges[1]
            .slots
            .write_in(w, pa, v, size, &mut self.ram);
        true
    }

    /// Which window of the Rage 128 a physical address falls in.
    /// What a read of physical `pa` would return, for RAM, the boot ROM
    /// (as the flash answers now) and the Rage 128's frame-buffer window
    /// only, without a read's side effects (no register is read, nothing
    /// is logged): `None` for the devices. A debugger's view.
    pub fn peek8(&self, pa: u32) -> Option<u8> {
        if let Some(&b) = self.ram.get(pa as usize) {
            return Some(b);
        }
        if pa >= ROM_WINDOW {
            return Some(self.rom_byte(rom_offset(pa)));
        }
        // (The window's base as the card last saw it assigned.)
        let r = self.rage.as_ref()?;
        let fb = r.bars.0;
        (fb != 0 && (fb..fb.wrapping_add(r.fb_window())).contains(&pa))
            .then(|| r.fb_peek(pa - fb, 1) as u8)
    }

    /// The offset of `pa` in the Rage 128's frame-buffer window, for the
    /// direct path of loads and stores (ahead of the device chain, as RAM
    /// is). The window is where `rage_window` last found BAR 0: it looks
    /// on every device access, and a configuration write looks at once,
    /// so a moved BAR is seen before the next access. Not while device
    /// accesses are being logged, so the log still has them all.
    #[inline]
    fn fb_offset(&self, pa: u32) -> Option<u32> {
        let r = self.rage.as_ref()?;
        let fb = r.bars.0;
        let o = pa.wrapping_sub(fb);
        (fb != 0 && o < r.fb_window() && !self.log_io).then_some(o)
    }

    fn rage_window(&mut self, pa: u32) -> Option<RageWindow> {
        let r = self.rage.as_ref()?;
        let (window, mmio_size, radeon) = (r.fb_window(), r.mmio_size(), r.is_radeon());
        let fb = self.bridges[0].bar(DEV_RAGE, 0, 0);
        let mmio = self.bridges[0].bar(DEV_RAGE, 0, 2);
        self.rage.as_mut().expect("card").bars = (fb, mmio);
        if fb != 0 && (fb..fb.wrapping_add(window)).contains(&pa) {
            return Some(RageWindow::Fb(pa - fb));
        }
        if mmio != 0 && (mmio..mmio.wrapping_add(mmio_size)).contains(&pa) {
            return Some(RageWindow::Mmio(pa - mmio));
        }
        if radeon {
            let rom = self.bridges[0]
                .function(DEV_RAGE, 0)
                .and_then(|f| f.rom_window());
            if let Some((base, size)) = rom {
                if (base..base.wrapping_add(size)).contains(&pa) {
                    return Some(RageWindow::Rom(pa - base));
                }
            }
        }
        None
    }

    /// A read of `size` bytes of the AGP card's expansion ROM at `o` (as a
    /// big-endian value; past the image, ones).
    fn agp_rom_read(&mut self, o: u32, size: u8) -> u32 {
        if self.agp_rom.is_none() {
            let edid = self
                .rage
                .as_ref()
                .map(|r| r.ddc.image.clone())
                .unwrap_or_default();
            self.agp_rom = Some(mac_devices::radeon_rom::rom(&edid));
        }
        let rom = self.agp_rom.as_deref().unwrap_or_default();
        (0..u32::from(size)).fold(0, |v, k| {
            let b = rom.get((o + k) as usize).copied().unwrap_or(0xFF);
            v << 8 | u32::from(b)
        })
    }

    /// Run the indirect buffers the Rage 128's command stream asked for:
    /// fetched from system memory through the card's GART, little-endian
    /// dwords, as its bus master reads them.
    fn rage_indirect_buffers(&mut self) {
        let Some(r) = self.rage.as_mut() else {
            return;
        };
        if r.is_radeon() {
            let host = self.bridges[0].function(DEV_HOST, 0).map(|f| {
                (
                    f.read(u32::from(agp::GART_BASE)),
                    f.read(u32::from(agp::AGP_BASE)),
                    f.read(u32::from(agp::GART_CTRL)),
                )
            });
            let mut mem = AgpMaster {
                ram: &mut self.ram,
                gart: host.unwrap_or_default(),
            };
            r.radeon_service(&mut mem);
            return;
        }
        let ram = &self.ram;
        let le = |pa: u32| {
            let i = pa as usize;
            ram.get(i..i + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        // (A buffer may ask for another; a bound keeps a bad table from
        // looping.)
        for _ in 0..64 {
            let Some((off, size)) = r.pending_ib.take() else {
                return;
            };
            let words: Vec<u32> = (0..size)
                .map(|k| le(r.gart_address(off.wrapping_add(4 * k), le)))
                .collect();
            // The 3D engine reads vertex arrays through the same GART.
            r.execute_buffer_with(&words, &mut mac_devices::radeon_cp::SystemRam(ram));
        }
    }

    /// Put the GMAC Ethernet controller on the internal PCI bus: Open
    /// Firmware's own driver then builds `/pci@f4000000/ethernet@f`
    /// (`compatible gmac`) with its `ethernet-phy`.
    pub fn attach_gmac(&mut self) {
        if self.gmac.is_some() {
            return;
        }
        let mut f = PciFunction::new(0x106B, 0x0021, 0x02_0000, 0);
        f.set_interrupt_pin(1);
        f.set_bar(0, gmac::BAR_SIZE, 0x00);
        self.bridges[2].add(DEV_GMAC, 0, f);
        self.gmac = Some(gmac::Gmac::new());
    }

    /// Put the FireWire controller on the internal PCI bus: Open Firmware
    /// then builds `/pci@f4000000/firewire@e`. Nothing is on its cable
    /// ([`firewire`]).
    ///
    /// UniNorth's revision becomes 7 (1.0.10) with it. On an earlier one
    /// (the register otherwise reads 0) the firmware's driver calls the
    /// cell bad: it writes the GUID, stops the clock and makes no node.
    pub fn attach_firewire(&mut self) {
        self.uni_n[3] = UNI_N_REV_FIREWIRE;
        if self.firewire.is_some() {
            return;
        }
        let mut f = PciFunction::new(0x106B, 0x0018, 0x0C_0010, 0);
        f.set_interrupt_pin(1);
        f.set_bar(0, firewire::BAR_SIZE, 0x00);
        self.bridges[2].add(DEV_FIREWIRE, 0, f);
        self.firewire = Some(firewire::Firewire::new());
    }

    /// The offset of `pa` in the FireWire controller's register window.
    fn firewire_window(&mut self, pa: u32) -> Option<u32> {
        self.firewire.as_ref()?;
        let bar = self.bridges[2].bar(DEV_FIREWIRE, 0, 0);
        (bar != 0 && (bar..bar + firewire::BAR_SIZE).contains(&pa)).then(|| pa - bar)
    }

    /// The offset of `pa` in the GMAC's register window (BAR 0).
    fn gmac_window(&mut self, pa: u32) -> Option<u32> {
        self.gmac.as_ref()?;
        let bar = self.bridges[2].bar(DEV_GMAC, 0, 0);
        (bar != 0 && (bar..bar + gmac::BAR_SIZE).contains(&pa)).then(|| pa - bar)
    }

    /// A frame from the network for the GMAC.
    pub fn enet_receive(&mut self, frame: &[u8]) {
        if let Some(g) = self.gmac.as_mut() {
            g.receive(frame);
            g.deliver(&mut self.ram);
        }
    }

    /// The frames the Mac sent through the GMAC since the last call.
    pub fn enet_take_sent(&mut self) -> Vec<Vec<u8>> {
        self.gmac
            .as_mut()
            .map(gmac::Gmac::take_sent)
            .unwrap_or_default()
    }

    /// Put a Rage 128 Pro on the AGP bus.
    pub fn attach_rage128(&mut self) {
        self.attach_rage128_as(rage128::DEVICE);
    }

    /// Put a Rage 128 on the AGP bus with PCI device ID `device` (the
    /// Radeon 7500's ID puts a Radeon 7500 there: [`G4Bus::attach_radeon7500`]).
    pub fn attach_rage128_as(&mut self, device: u16) {
        if device == rage128::radeon::DEVICE {
            self.attach_radeon7500();
            return;
        }
        let mut f = PciFunction::new(rage128::VENDOR, device, 0x03_0000, 0);
        // INTA#: Open Firmware gives the card's node `interrupts` 0x30
        // (the AGP bridge's interrupt-map), which the Mac OS driver uses
        // for its vertical-blank interrupt.
        f.set_interrupt_pin(1);
        f.set_bar(0, rage128::FB_WINDOW, 0x08);
        f.set_bar(1, 0x100, 0x01);
        f.set_bar(2, rage128::MMIO_SIZE, 0x00);
        self.bridges[0].add(DEV_RAGE, 0, f);
        self.rage = Some(rage128::Rage128::new());
        self.rage_device = Some(device);
    }

    /// The AGP card's configuration space as its registers mirror it
    /// (the Radeon's `0xF00`-`0xFFF`): a read.
    fn agp_config_read(&mut self, o: u32) -> u32 {
        self.bridges[0]
            .function(DEV_RAGE, 0)
            .map_or(0, |f| f.read(o & 0xFC))
    }

    /// Put an ATI Radeon 7500 (RV200, `1002:5157`) on the AGP bus in the
    /// Rage 128's place: BAR0 its 128 MB frame-buffer window
    /// (prefetchable), BAR1 256 bytes of I/O, BAR2 its 64 KB of registers,
    /// subsystem `1002:013A`, INTA# (OpenPIC `0x30`, as the Rage 128), and
    /// an expansion ROM made here ([`mac_devices::radeon_rom`]) whose
    /// FCode makes the `ATY,Rage6` node and drives the screen in Open
    /// Firmware.
    pub fn attach_radeon7500(&mut self) {
        use rage128::radeon;
        let mut f = PciFunction::new(
            rage128::VENDOR,
            radeon::DEVICE,
            mac_devices::radeon_rom::CLASS,
            radeon::REVISION,
        );
        f.set_interrupt_pin(1);
        f.set_bar(0, radeon::FB_WINDOW, 0x08);
        f.set_bar(1, 0x100, 0x01);
        f.set_bar(2, radeon::MMIO_SIZE, 0x00);
        f.set_read_only(
            0x2C,
            u32::MAX,
            u32::from(radeon::SUBSYSTEM) << 16 | u32::from(radeon::SUBSYSTEM_VENDOR),
        );
        f.set_rom(mac_devices::radeon_rom::ROM_BYTES);
        // Power management at 0x50 (D1 and D2), then AGP at 0x58: AGP 2.0,
        // 4x, 2x and 1x, sideband addressing, fast writes, 32 requests.
        f.set_read_only(0x04, 0x0010_0000, 0x0010_0000);
        f.set_read_only(0x34, 0xFF, 0x50);
        f.set_read_only(0x50, u32::MAX, 0x0602_5801);
        agp::add_capability(&mut f, 0x58, agp::RADEON_STATUS);
        self.bridges[0].add(DEV_RAGE, 0, f);
        // The bridge's own AGP capability and GART (see [`agp`]).
        if let Some(host) = self.bridges[0].function(DEV_HOST, 0) {
            host.set_read_only(0x04, 0x0010_0000, 0x0010_0000);
            host.set_read_only(0x34, 0xFF, agp::HOST_CAP.into());
            agp::add_capability(host, agp::HOST_CAP, agp::HOST_STATUS);
            host.set_read_only(agp::STATUS, agp::IDLE, agp::IDLE);
        }
        self.rage = Some(rage128::Rage128::radeon7500());
        self.rage_device = Some(radeon::DEVICE);
        self.agp_rom = None;
    }

    /// The USB controller a physical address belongs to (its BAR, 4 KB),
    /// with the offset.
    fn usb_window(&mut self, pa: u32) -> Option<(usize, u32)> {
        for (n, dev) in DEV_USB.iter().enumerate() {
            let bar = self.bridges[1].bar(*dev, 0, 0);
            if bar != 0 && (bar..bar + 0x1000).contains(&pa) {
                return Some((n, pa - bar));
            }
        }
        None
    }
}

impl G4Bus {
    /// Advance the devices by `instructions` processor instructions.
    pub fn advance(&mut self, instructions: u32) {
        self.dev_accum += u64::from(instructions) * 7_834;
        let per = u64::from(self.mips.max(1)) * 1000;
        let cycles = (self.dev_accum / per) as u32;
        self.dev_accum %= per;
        if cycles > 0 {
            let rom = Some((ROM_BASE, &self.rom[..]));
            self.keylargo.advance(cycles, &mut self.ram, rom);
            for (n, usb) in self.usb.iter_mut().enumerate() {
                usb.advance(cycles, &mut self.ram);
                self.keylargo.mpic.set_source(USB_IRQ[n], usb.irq());
            }
            let slots = &mut self.bridges[1].slots;
            slots.advance(cycles, &mut self.ram);
            for (irq, line) in slots.irqs() {
                self.keylargo.mpic.set_source(irq, line);
            }
            if let Some(g) = self.gmac.as_mut() {
                if g.pending() > 0 {
                    g.deliver(&mut self.ram);
                }
                self.keylargo.mpic.set_source(gmac::IRQ, g.irq());
            }
            if let Some(f) = self.firewire.as_ref() {
                self.keylargo.mpic.set_source(firewire::IRQ, f.irq());
            }
            if let Some(r) = self.rage.as_mut() {
                r.advance(cycles);
                self.keylargo.mpic.set_source(rage128::IRQ, r.irq());
                if r.firmware_edid_due() {
                    r.replace_firmware_edid(&mut self.ram);
                }
            }
        }
    }
}

/// The offset in the 1 MB flash that an address in the ROM window reaches.
fn rom_offset(pa: u32) -> usize {
    (pa as usize) & (ROM_SIZE - 1)
}

fn ones(size: u8) -> u32 {
    if size == 4 {
        u32::MAX
    } else {
        (1 << (8 * size)) - 1
    }
}

/// The `size` bytes at byte `o` of a little-endian register, as the
/// big-endian value the processor's load sees.
fn extract_le(le: u32, o: u32, size: u8) -> u32 {
    let bytes = le.to_le_bytes();
    let mut v = 0;
    for k in 0..u32::from(size) {
        v = v << 8 | u32::from(bytes[((o + k) & 3) as usize]);
    }
    v
}

/// A big-endian store of `size` bytes at byte `o` of a little-endian
/// register: (value, byte mask) in the register's order.
fn insert_le(v: u32, o: u32, size: u8) -> (u32, u32) {
    let mut le = 0;
    let mut mask = 0;
    for k in 0..u32::from(size) {
        let byte = (v >> (8 * (u32::from(size) - 1 - k))) & 0xFF;
        let pos = 8 * ((o + k) & 3);
        le |= byte << pos;
        mask |= 0xFF << pos;
    }
    (le, mask)
}

fn be(mem: &[u8], o: usize, size: u8) -> u32 {
    (0..usize::from(size)).fold(0, |v, k| v << 8 | u32::from(mem[o + k]))
}

fn put_be(mem: &mut [u8], o: usize, v: u32, size: u8) {
    for k in 0..usize::from(size) {
        mem[o + k] = (v >> (8 * (usize::from(size) - 1 - k))) as u8;
    }
}

impl Bus for G4Bus {
    fn external_interrupt(&mut self) -> bool {
        self.keylargo.mpic.irq()
    }

    /// The Anubus Virtual Display's Mac OS driver calling its card
    /// (`mac_devices::anubus_rom`): `DoDriverIO`'s arguments are in
    /// `r3`-`r7`, the driver's data section in `r2`; the result goes back
    /// in `r3`.
    fn emulator_call(&mut self, cpu: &mut Cpu, instr: u32) -> bool {
        if instr != mac_devices::anubus_rom::CALL {
            return false;
        }
        // The card's Mac OS driver calling its model: the registers go
        // there and back, the caller's memory is reached through the
        // processor's translation.
        let mut gpr = cpu.gpr;
        let slots = &mut self.bridges[1].slots;
        let mut mem = mac_devices::anubus_ndrv::TranslatedRam::new(&mut self.ram, |ram, ea, w| {
            let kind = if w {
                ppc_core::Access::Write
            } else {
                ppc_core::Access::Read
            };
            cpu.ram_index(ram, ea, kind)
        });
        if !slots.anubus_call(&mut mem, &mut gpr) {
            return false;
        }
        let wrote = mem.into_writes();
        if let Some(card) = slots.anubus() {
            card.wrote.extend(wrote);
        }
        cpu.gpr = gpr;
        true
    }

    fn read8(&mut self, pa: u32) -> u8 {
        if let Some(&b) = self.ram.get(pa as usize) {
            return b;
        }
        if let Some(o) = self.fb_offset(pa) {
            return self.rage.as_mut().expect("window").fb_read(o, 1) as u8;
        }
        if pa >= ROM_WINDOW {
            return self.rom_byte(rom_offset(pa));
        }
        self.dev_read(pa, 1) as u8
    }

    fn write8(&mut self, pa: u32, v: u8) {
        if let Some(b) = self.ram.get_mut(pa as usize) {
            *b = v;
            return;
        }
        if let Some(o) = self.fb_offset(pa) {
            self.rage
                .as_mut()
                .expect("window")
                .fb_write(o, u32::from(v), 1);
            return;
        }
        if pa >= ROM_WINDOW {
            self.rom_write(pa, u32::from(v), 1);
            return;
        }
        self.dev_write(pa, u32::from(v), 1);
    }

    fn read16(&mut self, pa: u32) -> u16 {
        let i = pa as usize;
        if let Some(b) = self.ram.get(i..i + 2) {
            return u16::from_be_bytes([b[0], b[1]]);
        }
        if let Some(o) = self.fb_offset(pa) {
            return self.rage.as_mut().expect("window").fb_read(o, 2) as u16;
        }
        if pa >= ROM_WINDOW {
            let o = rom_offset(pa);
            return u16::from_be_bytes([self.rom_byte(o), self.rom_byte((o + 1) & (ROM_SIZE - 1))]);
        }
        self.dev_read(pa, 2) as u16
    }

    fn write16(&mut self, pa: u32, v: u16) {
        let i = pa as usize;
        if let Some(b) = self.ram.get_mut(i..i + 2) {
            b.copy_from_slice(&v.to_be_bytes());
            return;
        }
        if let Some(o) = self.fb_offset(pa) {
            self.rage
                .as_mut()
                .expect("window")
                .fb_write(o, u32::from(v), 2);
            return;
        }
        if pa >= ROM_WINDOW {
            self.rom_write(pa, u32::from(v), 2);
            return;
        }
        self.dev_write(pa, u32::from(v), 2);
    }

    #[inline]
    fn fetch32(&mut self, pa: u32) -> u32 {
        let i = pa as usize;
        if let Some(b) = self.ram.get(i..i + 4) {
            return u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        self.read32(pa)
    }

    fn is_device(&self, pa: u32) -> bool {
        (pa as usize) >= self.ram.len() && pa < ROM_WINDOW
    }

    fn ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }

    fn read32(&mut self, pa: u32) -> u32 {
        let i = pa as usize;
        if let Some(b) = self.ram.get(i..i + 4) {
            return u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        if let Some(o) = self.fb_offset(pa) {
            return self.rage.as_mut().expect("window").fb_read(o, 4);
        }
        if pa >= ROM_WINDOW && rom_offset(pa) <= ROM_SIZE - 4 {
            let o = rom_offset(pa);
            return u32::from_be_bytes([
                self.rom_byte(o),
                self.rom_byte(o + 1),
                self.rom_byte(o + 2),
                self.rom_byte(o + 3),
            ]);
        }
        self.dev_read(pa, 4)
    }

    fn write32(&mut self, pa: u32, v: u32) {
        let i = pa as usize;
        if let Some(b) = self.ram.get_mut(i..i + 4) {
            b.copy_from_slice(&v.to_be_bytes());
            return;
        }
        if let Some(o) = self.fb_offset(pa) {
            self.rage.as_mut().expect("window").fb_write(o, v, 4);
            return;
        }
        if pa >= ROM_WINDOW {
            self.rom_write(pa, v, 4);
            return;
        }
        self.dev_write(pa, v, 4);
    }
}

/// Where the flash's 128-byte system-configuration record is: signature
/// `C99C`, product ID at `+2`, the record's Adler-32 in its last 4 bytes.
pub const CONFIG_RECORD: usize = 0x3F00;

/// The board ID this machine presents in the configuration record. Open
/// Firmware 4.2.8f1 (its `build-sawteeth-slot-names`) maps raw ID `0x23C1`
/// to product `0x20C1` (`PowerMac3,1`) and only for that ID (or `0x20C4`)
/// declares the PCI bus's built-in devices `23,MAC-IO,24,USB0,25,USB1`;
/// with the updater's `Sawtooth` record (`0x20C1`) it probes no USB, the
/// device tree has no `usb` nodes, the Mac OS ROM leaves `$2408` bit 2
/// clear, its ADB Manager installs no hook in ExpandMem `+0x294`, and
/// `USBShim` calls that null hook: system error 10 at start-up. The
/// record is per-board data (the updater keeps a board's own when no
/// record matches it), so the machine supplies it; whether a real
/// Sawtooth's flash holds `0x23C1` was not checked against hardware.
pub const BOARD_ID: u16 = 0x23C1;

/// Where the Ethernet address is in the flash: Open Firmware's
/// `platform-mac-address` is `config-block + 0x81` (6 bytes), and
/// `config-block` is its copy of the flash from [`CONFIG_RECORD`].
pub const MAC_ADDRESS: usize = CONFIG_RECORD + 0x81;

/// Put `mac` in the flash where Open Firmware reads the machine's Ethernet
/// address, when that place is blank (all `FF`, as in a dumped ROM: the
/// address is per machine). Open Firmware makes the GMAC node's
/// `local-mac-address` from it; with none, it makes no such property and
/// the Mac OS has no address for its Ethernet driver.
pub fn set_mac_address(rom: &mut [u8], mac: &[u8; 6]) {
    if let Some(slot) = rom.get_mut(MAC_ADDRESS..MAC_ADDRESS + 6) {
        if slot.iter().all(|&b| b == 0xFF) {
            slot.copy_from_slice(mac);
        }
    }
}

/// Put `id` in the configuration record of `rom` (when the record is
/// valid and is a `0x20C1` one) and recompute its checksum.
pub fn set_board_id(rom: &mut [u8], id: u16) {
    let r = CONFIG_RECORD;
    if rom.len() < r + 0x80 || rom[r..r + 2] != [0xC9, 0x9C] || rom[r + 2..r + 4] != [0x20, 0xC1] {
        return;
    }
    rom[r + 2..r + 4].copy_from_slice(&id.to_be_bytes());
    let sum = adler32(&rom[r..r + 0x7C]);
    rom[r + 0x7C..r + 0x80].copy_from_slice(&sum.to_be_bytes());
}

/// Adler-32 (the checksum Apple's firmware updater uses for its sections).
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    b << 16 | a
}

/// Command, Option, O, F as HID keyboard usages (Open Firmware's
/// `_cold-init` compares the keys down with `E3 E2 12 09`).
pub const OPEN_FIRMWARE_KEYS: [u8; 4] = [hid::LEFT_GUI, hid::LEFT_ALT, 0x12, 0x09];

/// What a saved state starts with.
// 2: the Anubus display's 3D engine (a card's saved layout has no field
//    names: a format 1 state with that card read wrongly from the card on).
// 3: the FireWire controller, a field in the middle of the bus.
// 4: the OpenPIC's latched edges (`Mpic::pending`).
// 5: the sound cell's Burgundy fields (the Blue and White G3's codec;
//    the cell is shared).
const STATE_MAGIC: &[u8; 8] = b"G4SAWTH5";

/// Mac OS X 10.2's arrow: where its tip is in the hardware cursor's
/// picture (see [`Sawtooth::pointer`]).
const OSX_HOTSPOT: (i32, i32) = (3, 3);

/// Where Mac OS X's arrow pointer is drawn in an `XRGB` frame `w` pixels
/// wide: its tip, the hot spot. The arrow is black with a white outline;
/// its first eight rows are 1 to 8 black pixels from the tip's column,
/// each run followed by a white one (and, off the screen's left edge, a
/// white one before it). Of several matches, the one nearest `near`.
pub fn find_arrow(w: u32, h: u32, px: &[u32], near: Option<(i32, i32)>) -> Option<(i32, i32)> {
    let (w, h) = (w as usize, h as usize);
    let channels = |p: u32| [p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF];
    let black = |p: u32| channels(p).iter().all(|&c| c < 0x30);
    let white = |p: u32| channels(p).iter().all(|&c| c > 0xE0);
    let at = |x: usize, y: usize| px[y * w + x];
    let mut best: Option<((i32, i32), i64)> = None;
    for y in 0..h.saturating_sub(8) {
        for x in 0..w.saturating_sub(9) {
            if !black(at(x, y)) {
                continue;
            }
            let arrow = (0..8).all(|k| {
                (0..=k).all(|j| black(at(x + j, y + k)))
                    && white(at(x + k + 1, y + k))
                    && (x == 0 || white(at(x - 1, y + k)))
            });
            if arrow {
                let p = (x as i32, y as i32);
                let d = near.map_or(0, |(nx, ny)| {
                    i64::from(nx - p.0).pow(2) + i64::from(ny - p.1).pow(2)
                });
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((p, d));
                }
            }
        }
    }
    best.map(|(p, _)| p)
}

/// A checksum that ties a saved state to its ROM: the flash without its
/// NVRAM blocks, which change as the machine runs and are in the state.
fn rom_sum(rom: &[u8]) -> u32 {
    rom.iter()
        .enumerate()
        .filter(|(i, _)| !flash::Flash::covers(*i))
        .fold(rom.len() as u32, |a, (i, &b)| {
            a.rotate_left(5) ^ u32::from(b).wrapping_add(i as u32)
        })
}

/// The whole machine.
pub struct Sawtooth {
    pub cpu: Cpu,
    pub bus: G4Bus,
    /// Resets taken (the PMU's RESET command, e.g. Open Firmware's
    /// `reset-all`).
    pub resets: u32,
    /// Video frames run by [`Sawtooth::step_frame`].
    pub frames: u64,
    /// Use the processor's instruction cache (on by default) for code in RAM
    /// and in the flash's window: instruction fetches only (data reads of
    /// the flash still see its command state, and code does not run from
    /// the NVRAM sectors it programs).
    pub icache: bool,
    /// Pages of the instruction cache (see `ppc_core::DEFAULT_CODE_PAGES`):
    /// `PPC_JIT_PAGES` from the environment, else the default. Change it
    /// with `set_code_pages`.
    code_pages: usize,
    /// The network the GMAC is connected to (a user-mode NAT to the
    /// host's); frames move once per sixtieth of a guest second.
    pub nat: Option<mac_devices::slirp::Nat>,
    /// The instruction count at which the NAT is next pumped.
    nat_due: u64,
    /// [`Sawtooth::pointer`] reads the Rage 128's hardware cursor instead
    /// of the Mac OS's low memory (for Mac OS X; headless runs set it).
    pub pointer_from_cursor: bool,
    /// Where [`find_arrow`] last saw the pointer in the frame (Mac OS X at
    /// 256 colours draws it itself; see [`Sawtooth::pointer`]).
    last_drawn_pointer: Option<(i32, i32)>,
}

/// The front-side bus clock (UniNorth, 100 MHz; Open Firmware measures
/// 99.8). The processor clock is a multiple of it set by the PLL straps.
pub const BUS_MHZ: u32 = 100;

/// The time base's rate in guest time with [`Sawtooth::set_mips`]
/// (50 MHz: two instructions a tick at 100 MIPS, as `new` sets it).
pub const TIME_BASE_MHZ: u32 = 50;

/// The 7400's PLL configuration codes (HID1 bits 31-28) and the bus
/// multiples they select, as Open Firmware 4.2.8f1 decodes them (checked
/// for 3.5x, 4.5x, 5x and 9x; the rest from the same table).
pub const PLL_RATIOS: [(u32, u32); 12] = [
    // (code, ratio x 10)
    (0b1000, 30),
    (0b1110, 35),
    (0b1010, 40),
    (0b0111, 45),
    (0b1011, 50),
    (0b1001, 55),
    (0b1101, 60),
    (0b0101, 65),
    (0b0010, 70),
    (0b1100, 80),
    (0b0000, 90),
    (0b0110, 100),
];

impl Sawtooth {
    /// A machine with `ram_mb` of RAM and its USB keyboard and mouse
    /// plugged in (see [`Sawtooth::attach_usb_hid`]).
    pub fn new(ram_mb: usize) -> Sawtooth {
        let mut cpu = Cpu::with_model(CpuModel::Ppc7400);
        // Firmware delay loops spin on the time base (as on the G3).
        cpu.tb_div = 2;
        let mut m = Sawtooth {
            cpu,
            bus: G4Bus::new(ram_mb),
            resets: 0,
            frames: 0,
            icache: true,
            code_pages: ppc_core::code_pages(ppc_core::DEFAULT_CODE_PAGES),
            nat: None,
            pointer_from_cursor: false,
            last_drawn_pointer: None,
            nat_due: 0,
        };
        m.attach_usb_hid();
        m
    }

    /// Set the processor clock (MHz) through the PLL straps Open Firmware
    /// reads (`clock-frequency` in `/cpus/PowerPC,G4@0`); false for a clock
    /// that is no multiple of the bus in [`PLL_RATIOS`]. A power-on value:
    /// call before the machine runs.
    pub fn set_cpu_mhz(&mut self, mhz: u32) -> bool {
        let Some(&(code, _)) = PLL_RATIOS.iter().find(|(_, r)| r * BUS_MHZ == mhz * 10) else {
            return false;
        };
        self.cpu.hid1 = (self.cpu.hid1 & 0x0FFF_FFFF) | code << 28;
        true
    }

    /// The processor clock the PLL straps give (MHz).
    pub fn cpu_mhz(&self) -> u32 {
        let code = self.cpu.hid1 >> 28;
        PLL_RATIOS
            .iter()
            .find(|(c, _)| *c == code)
            .map_or(0, |(_, r)| r * BUS_MHZ / 10)
    }

    /// Fit another processor card: the 7400 (G4, AltiVec) or a 750 (G3,
    /// no vector unit). A power-on choice: call before the machine runs.
    pub fn set_cpu_model(&mut self, model: CpuModel) {
        self.cpu.model = model;
        // The Mac OS calibrates the card's thermal assist unit at start-up.
        self.cpu.thermal_750 = model == CpuModel::Ppc750;
    }

    /// Run the processor at `mips` million instructions a guest second,
    /// rounded down to a multiple of [`TIME_BASE_MHZ`] (at least that),
    /// with the time base kept at [`TIME_BASE_MHZ`]: two instructions a
    /// tick at 100, eight at 400. The Mac OS measures the time base once,
    /// at start-up, against KeyLargo's timer (device time), so the rate can
    /// change while it runs without its clock or timers drifting. Returns
    /// the rate set.
    pub fn set_mips(&mut self, mips: u32) -> u32 {
        let div = (mips / TIME_BASE_MHZ).max(1);
        self.bus.mips = div * TIME_BASE_MHZ;
        self.cpu.tb_div = div;
        self.bus.mips
    }

    /// The instructions run before the devices are next brought up to
    /// date: 10 device cycles' worth while a byte moves between the Mac
    /// and the PMU, 80 otherwise (see [`Sawtooth::run`]).
    pub fn slice(&self) -> u64 {
        let kl = &self.bus.keylargo;
        let cycles = if kl.pmu.busy(&kl.via) { 10 } else { 80 };
        (u64::from(self.bus.mips) * cycles / 8).clamp(16, 4096)
    }

    /// Run one video frame (a sixtieth of a guest second at
    /// [`G4Bus::mips`]; the Rage 128 keeps its own 60 Hz vertical blank in
    /// device time).
    pub fn step_frame(&mut self) {
        let n = u64::from(self.bus.mips.max(1)) * 1_000_000 / 60;
        self.run(n);
        self.frames += 1;
    }

    /// A key on the USB keyboard by its ADB key code (what the desktop
    /// sends every machine); false for a key with no USB usage.
    pub fn key_event(&mut self, adb_code: u8, down: bool) -> bool {
        match hid::adb_to_hid(adb_code) {
            Some(usage) => self.usb_key(usage, down),
            None => false,
        }
    }

    /// Move the USB mouse, keeping its button.
    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        let b = self.mouse_buttons();
        self.usb_mouse_event(dx, dy, b);
    }

    /// Press or release the USB mouse's (left) button.
    pub fn mouse_button(&mut self, down: bool) {
        self.usb_mouse_button(0, down);
    }

    /// Press or release the USB mouse's button `n` (0 left, 1 right, 2
    /// middle), the others as they are. Mac OS X takes the right button
    /// as a secondary click (Warcraft III's orders).
    pub fn usb_mouse_button(&mut self, n: u8, down: bool) {
        let b = self.mouse_buttons() & !(1 << n) | u8::from(down) << n;
        self.usb_mouse_event(0, 0, b);
    }

    /// Turn the USB mouse's wheel by `clicks` (up positive).
    pub fn usb_mouse_wheel(&mut self, clicks: i32) {
        if let Some(m) = self.usb_mouse() {
            m.turn_wheel(clicks);
        }
    }

    fn mouse_buttons(&mut self) -> u8 {
        self.usb_mouse().map_or(0, |m| m.buttons())
    }

    /// Hold Command-Option-O-F on the USB keyboard (from power-on, this
    /// stops Open Firmware at its prompt instead of starting the Mac OS).
    pub fn hold_open_firmware_keys(&mut self) {
        for k in OPEN_FIRMWARE_KEYS {
            self.usb_key(k, true);
        }
    }

    /// Release what [`Sawtooth::hold_open_firmware_keys`] held.
    pub fn release_open_firmware_keys(&mut self) {
        for k in OPEN_FIRMWARE_KEYS {
            self.usb_key(k, false);
        }
    }

    /// A hardware reset: the processor at its reset vector and the devices
    /// in their power-on state. RAM, the flash (with NVRAM), the PMU's clock
    /// and RAM, and the console logs are kept.
    pub fn reset(&mut self) {
        let tb_div = self.cpu.tb_div;
        let instructions = self.cpu.instructions;
        // The processor card stays what it is: its model and its PLL straps.
        let (model, pll) = (self.cpu.model, self.cpu.hid1 & 0xF000_0000);
        let thermal = self.cpu.thermal_750;
        self.cpu = Cpu::with_model(model);
        self.cpu.hid1 = pll;
        self.cpu.thermal_750 = thermal;
        self.cpu.tb_div = tb_div;
        self.cpu.instructions = instructions;
        self.resets += 1;
        let ram = std::mem::take(&mut self.bus.ram);
        let rom = std::mem::take(&mut self.bus.rom);
        let mut old = std::mem::replace(&mut self.bus, G4Bus::new(0));
        let mut bus = G4Bus::new(0);
        bus.ram = ram;
        bus.rom = rom;
        bus.uni_n_i2c.devices = old.uni_n_i2c.devices;
        bus.mips = old.mips;
        bus.flash.erases = old.flash.erases;
        bus.flash.programs = old.flash.programs;
        bus.log_io = old.log_io;
        // Plugged-in hardware stays: the video card (in its power-on
        // state) and the USB devices (reset, input still waiting kept).
        if let Some(dev) = old.rage_device {
            bus.attach_rage128_as(dev);
            // With the same monitor on it (its EDID).
            if let (Some(new), Some(was)) = (bus.rage.as_mut(), old.rage.as_mut()) {
                new.ddc = mac_devices::ddc::Eeprom::new(was.ddc.image.clone());
                // And its 3D on the GPU it drew on.
                new.adopt_3d(was);
            }
        }
        if old.gmac.is_some() {
            bus.attach_gmac();
        }
        if old.firewire.is_some() {
            bus.attach_firewire();
        }
        // The ATA drives stay on their cells, with their disks and discs,
        // in their power-on state. (They used to be left behind: after a
        // restart the Mac OS found no disk, and Mac OS X 10.2's Installer
        // restarted to the question-mark folder.)
        for (c, cell) in old.keylargo.ata.iter_mut().enumerate() {
            // The write checks and their record (`ANUBUS_VERIFY_WRITES`)
            // run on across the restart.
            let ata = &mut bus.keylargo.ata[c].ata;
            ata.verify_writes = cell.ata.verify_writes;
            ata.write_log = std::mem::take(&mut cell.ata.write_log);
            ata.write_mismatches = cell.ata.write_mismatches;
            for (u, drive) in cell.ata.drives.iter_mut().enumerate().take(2) {
                if let Some(mut d) = drive.take() {
                    d.power_on();
                    bus.keylargo.ata[c].attach(u, d);
                }
            }
        }
        // The cards stay in their slots, in their power-on state.
        bus.bridges[1].slots = std::mem::take(&mut old.bridges[1].slots);
        bus.bridges[1].slots.reset();
        let mut old_usb = old.usb;
        for (n, u) in old_usb.iter_mut().enumerate() {
            for (p, device) in u.devices.iter_mut().enumerate().take(ohci::PORTS) {
                if let Some(mut d) = device.take() {
                    d.reset();
                    bus.usb[n].attach(p, d);
                }
            }
        }
        let kl = &mut bus.keylargo;
        kl.pmu.clock = old.keylargo.pmu.clock;
        kl.pmu.pram = old.keylargo.pmu.pram;
        kl.pmu.history = old.keylargo.pmu.history;
        kl.console = old.keylargo.console;
        kl.console_b = old.keylargo.console_b;
        kl.serial_in = old.keylargo.serial_in;
        self.bus = bus;
    }

    /// Set the PMU's clock to `unix` seconds (local time, as the Mac keeps
    /// it).
    pub fn set_clock(&mut self, unix: i64) {
        // 1 January 1904 is 2,082,844,800 seconds before 1970.
        self.bus.keylargo.pmu.clock = (unix + 2_082_844_800) as u32;
    }

    /// The 16 KB of flash NVRAM (Open Firmware's variables and the Mac OS
    /// NVRAM partitions), to keep between sessions.
    pub fn nvram_image(&self) -> Vec<u8> {
        let o = flash::NVRAM_OFFSET;
        self.bus.rom[o..o + flash::NVRAM_SIZE].to_vec()
    }

    /// Restore what [`Sawtooth::nvram_image`] saved (after
    /// [`Sawtooth::load_rom`]); false for another size.
    pub fn load_nvram_image(&mut self, image: &[u8]) -> bool {
        if image.len() != flash::NVRAM_SIZE {
            return false;
        }
        let o = flash::NVRAM_OFFSET;
        self.bus.rom[o..o + flash::NVRAM_SIZE].copy_from_slice(image);
        true
    }

    /// The whole machine as bytes: the processor (the vector unit
    /// included), RAM, every device, the cards in the PCI slots with
    /// their memory, the flash's NVRAM blocks and the hard disk images.
    /// Not included: the rest of the ROM (the state is tied to it by a
    /// checksum), CD images (the discs in the drives stay), disks in
    /// sparse image files (their sectors are in the file), the network's
    /// connections, and what a 3dfx card's GPU rasteriser holds: call
    /// [`Sawtooth::sync_rasterisers`] first to bring that into the card's
    /// memory.
    pub fn save_state(&self) -> Vec<u8> {
        let disks: Vec<Option<&Vec<u8>>> = self
            .bus
            .keylargo
            .ata
            .iter()
            .flat_map(|c| c.ata.drives.iter())
            .map(|d| {
                d.as_ref()
                    .filter(|d| d.kind == mac_devices::ata::Kind::Disk)
                    .and_then(|d| d.image.as_ref())
            })
            .collect();
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&rom_sum(&self.bus.rom).to_le_bytes());
        let nvram = self.nvram_image();
        let parts = (
            &self.cpu,
            &self.bus,
            self.resets,
            self.frames,
            self.nat_due,
            nvram,
            disks,
        );
        out.extend(postcard::to_stdvec(&parts).expect("state serializes"));
        out
    }

    /// Before [`Sawtooth::save_state`]: what the 3dfx cards' GPU
    /// rasterisers drew, brought into the cards' memory.
    pub fn sync_rasterisers(&mut self) {
        self.bus.bridges[1].slots.sync_rasterisers();
        if let Some(r) = self.bus.rage.as_mut() {
            r.sync_3d();
        }
    }

    /// What draws the 3D of the AGP card and of the Rage 128 cards in
    /// the PCI slots: a Radeon switches at once, a Rage 128 takes a GPU
    /// at its first 3D draw. See `mac_devices::radeon_raster`.
    pub fn choose_radeon_3d(&mut self, b: mac_devices::radeon_raster::Radeon3dBackend) {
        match self.bus.rage.as_mut() {
            Some(r) if r.is_radeon() => r.choose_3d(b),
            Some(r) => r.want_3d(b),
            None => {}
        }
        self.bus.bridges[1].slots.choose_rage128_3d(b);
    }

    /// `RADEON_3D`'s choice for those cards, when it is set.
    pub fn choose_radeon_3d_from_env(&mut self) -> bool {
        use mac_devices::radeon_raster::Radeon3dBackend;
        let Some((b, _)) = Radeon3dBackend::from_env() else {
            return false;
        };
        match (self.bus.rage.as_mut(), b) {
            (Some(r), Some(b)) if !r.is_radeon() => r.want_3d(b),
            (Some(r), _) => {
                r.choose_3d_from_env();
            }
            (None, _) => {}
        }
        self.bus.bridges[1].slots.choose_rage128_3d_from_env();
        true
    }

    /// Restore what [`Sawtooth::save_state`] saved. The ROM must be the
    /// one the state was saved with (its NVRAM blocks apart, which the
    /// state brings); the drives keep their CD images and sparse disk
    /// files; a 3dfx card keeps the rasteriser it drew with, given the
    /// loaded memory anew; the network (not part of a state) stays as it
    /// is. Nothing changes when the state is refused.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let body = mac_core::state::strip_magic(data, STATE_MAGIC)?;
        let (sum, body) = body.split_at_checked(4).ok_or("the state is cut short")?;
        if sum != rom_sum(&self.bus.rom).to_le_bytes() {
            return Err("the state was saved with a different ROM".into());
        }
        type Parts = (Cpu, G4Bus, u32, u64, u64, Vec<u8>, Vec<Option<Vec<u8>>>);
        let (mut cpu, mut bus, resets, frames, nat_due, nvram, disks): Parts =
            postcard::from_bytes(body).map_err(|e| format!("the state does not load: {e}"))?;
        if nvram.len() != flash::NVRAM_SIZE {
            return Err("the state does not load: its NVRAM is the wrong size".into());
        }
        cpu.flush_tlb();
        // The JIT switch is the session's, not the state's.
        cpu.use_jit = self.cpu.use_jit;
        bus.rom = std::mem::take(&mut self.bus.rom);
        bus.log_io = self.bus.log_io;
        // The monitor is not in the state (its EDID is the hardware
        // plugged in, as across a reset): the one on the card stays, a
        // Desktop (CRT) one for instance.
        if let (Some(new), Some(was)) = (bus.rage.as_mut(), self.bus.rage.as_ref()) {
            new.ddc = mac_devices::ddc::Eeprom::new(was.ddc.image.clone());
        }
        // Which chip the AGP card is (not in the state): its device ID.
        if let (Some(r), Some(dev)) = (bus.rage.as_mut(), bus.rage_device) {
            r.set_chip(rage128::Chip::of_device(dev));
        }
        for (b, old) in bus.bridges.iter_mut().zip(&mut self.bus.bridges) {
            b.log = old.log.take();
        }
        // So does the AGP Radeon's 3D on the host GPU.
        if let (Some(new), Some(was)) = (bus.rage.as_mut(), self.bus.rage.as_mut()) {
            new.adopt_3d(was);
        }
        // A 3dfx card keeps the rasteriser it drew with (not in the
        // state): made anew, so that the GPU's copy of the card's memory
        // is the loaded one.
        bus.bridges[1]
            .slots
            .adopt_rasterisers(&self.bus.bridges[1].slots);
        let mut disks = disks.into_iter();
        let cells = bus.keylargo.ata.iter_mut().zip(&mut self.bus.keylargo.ata);
        for (c, old) in cells {
            // The write checks (`ANUBUS_VERIFY_WRITES`) and their record
            // are the session's, not in the state: they run on across a
            // load as across a restart. (They were switched off by a
            // load, which then checked nothing.)
            c.ata.verify_writes = old.ata.verify_writes;
            c.ata.write_log = std::mem::take(&mut old.ata.write_log);
            c.ata.write_mismatches = old.ata.write_mismatches;
            for (d, old) in c.ata.drives.iter_mut().zip(old.ata.drives.iter_mut()) {
                let saved = disks.next().flatten();
                let Some(d) = d else { continue };
                if let Some(o) = old.as_mut().filter(|o| o.kind == d.kind) {
                    d.sparse = std::mem::take(&mut o.sparse);
                }
                d.image = match d.kind {
                    mac_devices::ata::Kind::Disk => saved,
                    mac_devices::ata::Kind::CdRom => old
                        .as_mut()
                        .filter(|o| o.kind == mac_devices::ata::Kind::CdRom)
                        .and_then(|o| o.image.take()),
                };
            }
        }
        self.cpu = cpu;
        self.bus = bus;
        self.resets = resets;
        self.frames = frames;
        self.nat_due = nat_due;
        self.load_nvram_image(&nvram);
        Ok(())
    }

    /// Attach a hard disk image to ATA cell `cell` (0 = `ata-4`, the `hd`
    /// bus; 1 = `ata-3@20000`, `cd`/`zip`; 2 = `ata-3@21000`) as `unit`.
    pub fn attach_disk(&mut self, cell: usize, unit: usize, image: Vec<u8>) {
        self.bus.keylargo.ata[cell].attach(unit, mac_devices::ata::Drive::disk(image));
    }

    /// Attach a sparse disk image (used in place).
    pub fn attach_sparse_disk(
        &mut self,
        cell: usize,
        unit: usize,
        image: mac_core::sparse::SparseImage,
    ) {
        self.bus.keylargo.ata[cell].attach(unit, mac_devices::ata::Drive::sparse_disk(image));
    }

    /// Attach an ATAPI CD-ROM drive (with a disc or empty).
    pub fn attach_cdrom(&mut self, cell: usize, unit: usize, image: Option<Vec<u8>>) {
        self.bus.keylargo.ata[cell].attach(unit, mac_devices::ata::Drive::cdrom(image));
    }

    /// Install the 1 MB boot ROM image, presenting this machine's board
    /// identity in its system-configuration record (see [`BOARD_ID`]).
    pub fn load_rom(&mut self, image: &[u8]) -> bool {
        if !self.load_rom_exact(image) {
            return false;
        }
        set_board_id(&mut self.bus.rom, BOARD_ID);
        set_mac_address(&mut self.bus.rom, &gmac::DEFAULT_MAC);
        true
    }

    /// Install the boot ROM image as it is (no board identity applied).
    pub fn load_rom_exact(&mut self, image: &[u8]) -> bool {
        if image.len() != ROM_SIZE {
            return false;
        }
        self.bus.rom.copy_from_slice(image);
        true
    }

    /// `len` bytes of logical memory at `ea` as the processor's data
    /// accesses see them now (unmapped bytes read 0).
    pub fn read_logical(&mut self, ea: u32, len: u32) -> Vec<u8> {
        (0..len)
            .map(|k| {
                let a = ea.wrapping_add(k);
                self.cpu
                    .translate(&mut self.bus, a, ppc_core::Access::Read)
                    .map_or(0, |pa| self.bus.read8(pa))
            })
            .collect()
    }

    /// The product ID the flash's system-configuration record holds.
    pub fn board_id(&self) -> u16 {
        u16::from_be_bytes([
            self.bus.rom[CONFIG_RECORD + 2],
            self.bus.rom[CONFIG_RECORD + 3],
        ])
    }

    /// Plug the virtual USB keyboard into port 1 and the mouse into port 2
    /// of the first USB controller (`usb@18`).
    pub fn attach_usb_hid(&mut self) {
        self.bus.usb[0].attach(0, hid::HidDevice::keyboard());
        self.bus.usb[0].attach(1, hid::HidDevice::mouse());
    }

    /// Every USB controller: KeyLargo's two, then those on PCI cards.
    pub fn usb_controllers(&mut self) -> impl Iterator<Item = &mut ohci::Ohci> {
        let cards = self.bus.bridges[1]
            .slots
            .cards
            .iter_mut()
            .filter_map(|p| p.card.ohci());
        self.bus.usb.iter_mut().chain(cards)
    }

    /// The USB keyboard, if one is plugged in (into any controller).
    pub fn usb_keyboard(&mut self) -> Option<&mut hid::HidDevice> {
        self.usb_controllers()
            .flat_map(|u| u.devices.iter_mut())
            .flatten()
            .find(|d| d.kind == hid::Kind::Keyboard)
    }

    /// The USB mouse, if one is plugged in (into any controller).
    pub fn usb_mouse(&mut self) -> Option<&mut hid::HidDevice> {
        self.usb_controllers()
            .flat_map(|u| u.devices.iter_mut())
            .flatten()
            .find(|d| d.kind == hid::Kind::Mouse)
    }

    /// Put `card` in the PCI slot named `slot` (see [`PCI_SLOTS`]); false
    /// for a name that is not one. A power-on choice: call before the
    /// machine runs, then [`Sawtooth::sync_slot_probe`] once the NVRAM is
    /// in place.
    pub fn insert_pci_card(&mut self, slot: &str, card: Card) -> bool {
        let Some(info) = PCI_SLOTS.iter().find(|s| s.name == slot) else {
            return false;
        };
        self.bus.bridges[1].slots.insert(*info, card);
        true
    }

    /// [`Sawtooth::insert_pci_card`] with `rom` behind the card's
    /// expansion ROM register (Open Firmware runs its FCode when it
    /// probes the slot).
    pub fn insert_pci_card_with_rom(
        &mut self,
        slot: &str,
        card: Card,
        rom: Option<Vec<u8>>,
    ) -> bool {
        let Some(info) = PCI_SLOTS.iter().find(|s| s.name == slot) else {
            return false;
        };
        self.bus.bridges[1].slots.insert_with_rom(*info, card, rom);
        true
    }

    /// The card in the PCI slot named `slot`.
    pub fn pci_card(&mut self, slot: &str) -> Option<&mut Card> {
        let info = PCI_SLOTS.iter().find(|s| s.name == slot)?;
        self.bus.bridges[1].slots.card(info.dev)
    }

    /// Set Open Firmware variables in the flash NVRAM (as `setenv` with
    /// `sync-nvram`), e.g. `output-device` `ttya` to keep the console on
    /// the serial port when a PCI display card is in; false when they do
    /// not fit.
    pub fn set_of_variables(&mut self, vars: &[(&str, &str)]) -> bool {
        let o = flash::NVRAM_OFFSET;
        nvram::set_variables(&mut self.bus.rom[o..o + flash::NVRAM_SIZE], vars)
    }

    /// Write `bytes` at `at` in the Mac OS's XPRAM in the flash NVRAM
    /// ([`nvram::set_xpram`]); false when it has none yet.
    pub fn set_xpram(&mut self, at: usize, bytes: &[u8]) -> bool {
        let o = flash::NVRAM_OFFSET;
        nvram::set_xpram(&mut self.bus.rom[o..o + flash::NVRAM_SIZE], at, bytes)
    }

    /// Have Open Firmware probe the PCI slots exactly while a card is in
    /// one: add [`nvram::PROBE_SCRIPT`] to the flash NVRAM's `nvramrc`
    /// (with `use-nvramrc?` true), or take it out again, leaving whatever
    /// else the script holds. Call after the NVRAM image is loaded and the
    /// cards are in. Returns whether the NVRAM changed.
    pub fn sync_slot_probe(&mut self) -> bool {
        let on = !self.bus.bridges[1].slots.is_empty();
        let o = flash::NVRAM_OFFSET;
        nvram::set_probe_script(&mut self.bus.rom[o..o + flash::NVRAM_SIZE], on)
    }

    /// Type `text` on the USB keyboard (false without one).
    pub fn usb_type(&mut self, text: &str) -> bool {
        self.usb_keyboard().map(|k| k.type_text(text)).is_some()
    }

    /// Press or release a key (HID usage) on the USB keyboard.
    pub fn usb_key(&mut self, usage: u8, down: bool) -> bool {
        self.usb_keyboard().map(|k| k.key(usage, down)).is_some()
    }

    /// Move the USB mouse and set its buttons.
    pub fn usb_mouse_event(&mut self, dx: i32, dy: i32, buttons: u8) -> bool {
        self.usb_mouse()
            .map(|m| m.move_mouse(dx, dy, buttons))
            .is_some()
    }

    /// Where the Mac OS has the pointer: the low-memory global `Mouse`
    /// ($830, vertical then horizontal), as (x, y). Low memory is not at
    /// physical 0 on the G4 (physical $830 is exception code), so the
    /// address is translated with data translation on, whatever state the
    /// processor stopped in.
    ///
    /// With [`Sawtooth::pointer_from_cursor`] (Mac OS X, which keeps no
    /// such global), it is where the Rage 128's hardware cursor is.
    pub fn pointer(&mut self) -> (i32, i32) {
        if self.pointer_from_cursor {
            if let Some(r) = self.bus.rage.as_ref() {
                // CUR_HORZ_VERT_POSN and _OFF; CRTC_GEN_CNTL bit 16 is the
                // cursor's enable. Off, or parked at 2047, the WindowServer
                // draws the pointer itself with the scaler.
                let (pos, off) = (r.reg(0x264), r.reg(0x268));
                let x = (pos >> 16 & 0x7FFF) as i32 - (off >> 16 & 0x3F) as i32;
                let y = (pos & 0x7FFF) as i32 - (off & 0x3F) as i32;
                let on = r.reg(0x50) & 1 << 16 != 0 && x < 2047 && y < 2047;
                if on {
                    return (x + OSX_HOTSPOT.0, y + OSX_HOTSPOT.1);
                }
                // At 256 colours the WindowServer parks the hardware cursor
                // and draws the arrow into the frame with the processor:
                // find it there (the last place seen while it is another
                // shape, the I-beam for one).
                if r.mode().is_some_and(|m| m.2 == 8) {
                    if let Some((w, h, px)) = r.frame_xrgb() {
                        let near = self.last_drawn_pointer;
                        if let Some(p) = find_arrow(w, h, &px, near) {
                            self.last_drawn_pointer = Some(p);
                        }
                    }
                    if let Some(p) = self.last_drawn_pointer {
                        return p;
                    }
                }
                // A pointer it draws itself with the scaler (the I-beam at
                // thousands and millions): the middle of its picture (32 by
                // 32 or 16 by 16), near enough to click with.
                if let Some((sx, sy, w, h)) = r.sw_cursor {
                    return (sx + w / 2, sy + h / 2);
                }
                return (x + OSX_HOTSPOT.0, y + OSX_HOTSPOT.1);
            }
        }
        let msr = self.cpu.msr;
        self.cpu.msr |= 0x10;
        let pa = self
            .cpu
            .translate(&mut self.bus, 0x830, ppc_core::Access::Read);
        self.cpu.msr = msr;
        let Some(pa) = pa else {
            return (0, 0);
        };
        let w: Vec<u8> = (0..4).map(|k| self.bus.read8(pa + k)).collect();
        let v = i16::from_be_bytes([w[0], w[1]]);
        let h = i16::from_be_bytes([w[2], w[3]]);
        (i32::from(h), i32::from(v))
    }

    /// Move the pointer to (`x`, `y`) by feeding the USB mouse small steps
    /// and watching where the Mac OS puts it (it accelerates the mouse).
    /// False if it is not there (or within a pixel) after `frames` frames.
    pub fn point_at(&mut self, x: i32, y: i32, frames: u32) -> bool {
        let mut near = 0;
        for _ in 0..frames {
            let (cx, cy) = self.pointer();
            let (dx, dy) = (x - cx, y - cy);
            if dx == 0 && dy == 0 {
                return true;
            }
            if dx.abs() <= 1 && dy.abs() <= 1 {
                near += 1;
                if near > 8 {
                    return true;
                }
            }
            let step = |d: i32| {
                if d.abs() > 24 {
                    d.signum() * 6
                } else {
                    d.signum()
                }
            };
            self.usb_mouse_event(step(dx), step(dy), 0);
            self.step_frame();
            self.step_frame();
        }
        false
    }

    /// Point at (`x`, `y`) and click the mouse button there.
    pub fn click_at(&mut self, x: i32, y: i32) -> bool {
        let ok = self.point_at(x, y, 1200);
        self.usb_mouse_event(0, 0, 1);
        for _ in 0..8 {
            self.step_frame();
        }
        self.usb_mouse_event(0, 0, 0);
        for _ in 0..8 {
            self.step_frame();
        }
        ok
    }

    /// Press `x`, `y` and keep the button down (for a pop-up menu or a
    /// drag), then release it at (`to_x`, `to_y`).
    pub fn drag(&mut self, x: i32, y: i32, to_x: i32, to_y: i32) -> bool {
        let a = self.point_at(x, y, 1200);
        self.usb_mouse_event(0, 0, 1);
        for _ in 0..12 {
            self.step_frame();
        }
        let mut near = 0;
        for _ in 0..1200 {
            let (cx, cy) = self.pointer();
            let (dx, dy) = (to_x - cx, to_y - cy);
            if (dx == 0 && dy == 0)
                || (dx.abs() <= 1 && dy.abs() <= 1 && {
                    near += 1;
                    near > 8
                })
            {
                break;
            }
            let step = |d: i32| {
                if d.abs() > 24 {
                    d.signum() * 6
                } else {
                    d.signum()
                }
            };
            self.usb_mouse_event(step(dx), step(dy), 1);
            self.step_frame();
            self.step_frame();
        }
        for _ in 0..12 {
            self.step_frame();
        }
        self.usb_mouse_event(0, 0, 0);
        for _ in 0..12 {
            self.step_frame();
        }
        a
    }

    /// Type on the serial console (SCC channel A).
    pub fn serial_send(&mut self, text: &str) {
        self.bus.keylargo.serial_in.extend(text.bytes());
    }

    /// Run until `needle` appears in the console output after byte `from`
    /// (at most `max` instructions).
    pub fn run_until_console(&mut self, from: usize, needle: &str, max: u64) -> bool {
        let n = needle.as_bytes();
        let mut done = 0;
        loop {
            let c = &self.bus.keylargo.console;
            if c[from.min(c.len())..]
                .windows(n.len().max(1))
                .any(|w| w == n)
            {
                return true;
            }
            if done >= max {
                return false;
            }
            self.run(100_000);
            done += 100_000;
        }
    }

    /// Type one line at the Open Firmware prompt and run to the next
    /// prompt (at most `max` instructions): the prompt line, the command and
    /// what it printed, as a terminal shows it.
    pub fn of_command(&mut self, line: &str, max: u64) -> Option<String> {
        let c = &self.bus.keylargo.console;
        let at = c.len();
        let line_start = c.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.serial_send(line);
        self.serial_send("\r");
        if !self.run_until_console(at, " ok\r\n", max) {
            return None;
        }
        // The prompt may already have arrived in the same slice: look for it
        // after the " ok", not after the end of the output.
        let c = &self.bus.keylargo.console;
        let ok = at
            + c[at..]
                .windows(5)
                .position(|w| w == b" ok\r\n")
                .expect("found above");
        if !self.run_until_console(ok, "> ", max) {
            return None;
        }
        Some(mac_devices::console::plain_text(
            &self.bus.keylargo.console[line_start..],
        ))
    }

    /// What the guest has written to the serial console so far.
    pub fn console_text(&self) -> String {
        mac_devices::console::plain_text(&self.bus.keylargo.console)
    }

    /// Run `n` instructions, updating the devices and the interrupt input
    /// every 16.
    /// Hand the RAM that devices wrote (the DBDMA channels, the USB
    /// controllers) to the processor's instruction cache. The lists are
    /// emptied whether or not the cache is on.
    fn collect_device_writes(&mut self) {
        let kl = &mut self.bus.keylargo;
        let lists = kl
            .ata
            .iter_mut()
            .map(|cell| &mut cell.dma.wrote)
            .chain(kl.sound_dma.iter_mut().map(|ch| &mut ch.wrote))
            .chain(self.bus.usb.iter_mut().map(|usb| &mut usb.wrote))
            .chain(self.bus.gmac.iter_mut().map(|g| &mut g.wrote));
        for list in lists {
            for (lo, hi) in list.drain(..) {
                self.cpu.invalidate_code(lo, hi - lo);
            }
        }
        for (lo, hi) in self.bus.bridges[1].slots.take_writes() {
            self.cpu.invalidate_code(lo, hi - lo);
        }
    }

    /// Give the instruction cache `pages` pages (clamped; the environment's
    /// `PPC_JIT_PAGES` wins over it). It is declared again at the next
    /// [`Sawtooth::run`], dropping what was cached and compiled, so it is
    /// meant for before the start or with a reset.
    pub fn set_code_pages(&mut self, pages: usize) {
        let pages = ppc_core::code_pages(pages);
        if pages != self.code_pages {
            self.code_pages = pages;
            if self.icache && self.cpu.code_memory_set() {
                self.cpu.set_code_memory(0, 0, 0);
            }
        }
    }

    /// The pages the instruction cache is given (before the cap of RAM).
    pub fn code_pages(&self) -> usize {
        self.code_pages
    }

    pub fn run(&mut self, n: u64) {
        if self.icache != self.cpu.code_memory_set() {
            // A new or reset processor, or the switch moved.
            if self.icache {
                // RAM, and the flash's whole window (instruction fetches
                // only: data reads still see the flash's command state, and
                // code never runs from the NVRAM sectors being programmed,
                // which a real flash could not answer either).
                let rom = (u32::MAX - ROM_WINDOW) + 1;
                self.cpu.set_code_memory_pages(
                    self.bus.ram.len() as u32,
                    ROM_WINDOW,
                    rom,
                    self.code_pages,
                );
            } else {
                self.cpu.set_code_memory(0, 0, 0);
            }
        }
        self.bus.slot_window = None;
        let mut left = n;
        while left > 0 {
            // The devices are brought up to date every 10 device cycles
            // (1.25 microseconds of guest time) while a byte moves between
            // the Mac and the PMU, whose handshake is the shortest timing
            // here (16 cycles), and every 80 otherwise, whatever the
            // instruction rate: 125 or 1,000 instructions at 100 MIPS.
            // Each update ends a run of compiled code, and the few
            // instructions before it are interpreted, so short steps cost
            // a fifth of the time in a game. The choice is made from the
            // devices' saved state alone (a machine resumed from a state
            // takes the same steps). An interrupt raised by a device is
            // seen at the next update, so up to 10 microseconds late; one
            // the code has just acknowledged is not taken again
            // (`Bus::external_interrupt`).
            let chunk = left.min(self.slice());
            self.cpu.run(&mut self.bus, chunk);
            left -= chunk;
            self.bus.advance(chunk as u32);
            self.collect_device_writes();
            self.cpu.ext_irq = self.bus.keylargo.mpic.irq();
            if std::mem::take(&mut self.bus.keylargo.pmu.reset_requested) {
                self.reset();
            }
            if self.nat.is_some() && self.cpu.instructions >= self.nat_due {
                self.nat_due =
                    self.cpu.instructions + u64::from(self.bus.mips.max(1)) * 1_000_000 / 60;
                self.pump_network();
            }
        }
    }

    /// Move frames between the GMAC and the NAT.
    pub fn pump_network(&mut self) {
        let Some(nat) = self.nat.as_mut() else {
            return;
        };
        for f in self.bus.enet_take_sent() {
            nat.send(&f);
        }
        for f in nat.poll() {
            self.bus.enet_receive(&f);
        }
    }
}

#[cfg(test)]
mod tests;
