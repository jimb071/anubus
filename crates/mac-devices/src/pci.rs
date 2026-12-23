//! PCI functions, cards and slots, as the host bridges of the Beige G3
//! (Grackle) and the G4 (UniNorth) present them.
//!
//! [`PciFunction`] is one function's configuration space with its base
//! address registers and expansion ROM register. [`PciCard`] is what a
//! card in a slot does: its configuration space, the registers behind its
//! base address registers, an optional expansion ROM image, its interrupt
//! line and the time it is given. [`PciSlots`] holds the cards a machine's
//! slots have: it answers configuration cycles for their device numbers,
//! decodes the windows the firmware assigned them in PCI memory space
//! (which is the processor's physical address space on both machines), and
//! drives each slot's interrupt input. [`Card`] lists the cards there are,
//! by the names the desktop's profiles use.
//!
//! Only memory windows are decoded: a card with an I/O base address
//! register keeps it in configuration space, but nothing reaches it (the
//! two bridges put PCI I/O space at different processor addresses, and no
//! card here needs it yet).

use crate::usb_card::UsbCard;

/// A PCI function's configuration space (256 bytes, little-endian fields).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PciFunction {
    #[serde(with = "crate::bytes")]
    pub cfg: [u8; 256],
    /// Size of each base address register window (a power of two; 0 = the
    /// register is not implemented and reads zero).
    bar_size: [u32; 6],
    /// Size of the expansion ROM window (a power of two of 2 KB or more; 0
    /// = no expansion ROM: the register reads zero, as firmware sizing it
    /// expects of a card without one).
    rom_size: u32,
    /// Device-specific registers with read-only bits: (register offset,
    /// mask of the bits writes leave alone).
    #[serde(default)]
    read_only: Vec<(u8, u32)>,
    /// Device-specific registers that run a measurement when started (see
    /// [`PciFunction::set_instant_measurement`]).
    #[serde(default)]
    measurements: Vec<Measurement>,
}

/// A configuration register that runs a self-timed measurement: written
/// with `run` set, it finishes at once, its `counter` bits (counting down
/// while it runs) reading zero and its `result` bits holding `value`.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Measurement {
    pub reg: u8,
    pub run: u32,
    pub counter: u32,
    pub result: u32,
    pub value: u32,
}

impl PciFunction {
    pub fn new(vendor: u16, device: u16, class: u32, rev: u8) -> PciFunction {
        let mut cfg = [0u8; 256];
        cfg[0..2].copy_from_slice(&vendor.to_le_bytes());
        cfg[2..4].copy_from_slice(&device.to_le_bytes());
        cfg[8] = rev;
        cfg[9..12].copy_from_slice(&class.to_le_bytes()[..3]);
        PciFunction {
            cfg,
            bar_size: [0; 6],
            rom_size: 0,
            read_only: Vec::new(),
            measurements: Vec::new(),
        }
    }

    /// Make a register run a measurement that finishes as soon as it is
    /// started (software polls its counter down to zero, then reads the
    /// result; here the first poll finds it done).
    pub fn set_instant_measurement(&mut self, m: Measurement) {
        self.measurements.retain(|o| o.reg != m.reg & 0xFC);
        self.measurements.push(Measurement {
            reg: m.reg & 0xFC,
            ..m
        });
    }

    /// Make the `mask` bits of register `reg` (a device-specific one,
    /// 40 or above) read-only, holding `value`.
    pub fn set_read_only(&mut self, reg: u8, mask: u32, value: u32) {
        let r = usize::from(reg & 0xFC);
        let old = self.read(u32::from(reg));
        let v = (old & !mask) | (value & mask);
        self.cfg[r..r + 4].copy_from_slice(&v.to_le_bytes());
        self.read_only.retain(|&(g, _)| g != reg & 0xFC);
        self.read_only.push((reg & 0xFC, mask));
    }

    /// Implement base address register `n`: a window of `size` bytes with
    /// the type bits `flags` (bit 0 = I/O, bit 3 = prefetchable memory).
    pub fn set_bar(&mut self, n: usize, size: u32, flags: u8) {
        self.bar_size[n] = size;
        self.cfg[0x10 + 4 * n] = flags;
    }

    /// Implement the expansion ROM register (`0x30`) for a ROM of `len`
    /// bytes: the window is the next power of two, at least 2 KB.
    pub fn set_rom(&mut self, len: usize) {
        self.rom_size = (len.max(0x800) as u32).next_power_of_two();
    }

    /// The function's interrupt pin (1 = INTA#; 0 = none), which firmware
    /// reads to decide whether the device interrupts.
    pub fn set_interrupt_pin(&mut self, pin: u8) {
        self.cfg[0x3D] = pin;
    }

    pub fn read(&self, reg: u32) -> u32 {
        let r = (reg & 0xFC) as usize;
        u32::from_le_bytes([
            self.cfg[r],
            self.cfg[r + 1],
            self.cfg[r + 2],
            self.cfg[r + 3],
        ])
    }

    pub fn write(&mut self, reg: u32, v: u32) {
        let r = (reg & 0xFC) as usize;
        // The ID, class and status words are read-only.
        if matches!(r, 0 | 8 | 0x0C) {
            return;
        }
        let mut v = v;
        if (0x10..0x28).contains(&r) {
            // A base address register keeps only the bits above its size
            // (software writes all ones to learn it) and its type bits.
            let size = self.bar_size[(r - 0x10) / 4];
            if size == 0 {
                return;
            }
            let flags = u32::from(self.cfg[r]) & if self.cfg[r] & 1 != 0 { 3 } else { 0xF };
            v = (v & !(size - 1)) | flags;
        } else if r == 0x30 {
            // The expansion ROM's address (bits 31-11, those above its
            // size) and its decode enable (bit 0); without a ROM the
            // register reads zero whatever is written.
            if self.rom_size == 0 {
                return;
            }
            v &= !(self.rom_size - 1) & 0xFFFF_F800 | 1;
        } else if r == 0x3C {
            // Interrupt Pin, Min_Gnt and Max_Lat are read-only; only the
            // Interrupt Line byte is software's.
            v = (v & 0xFF)
                | (u32::from_le_bytes([0, self.cfg[0x3D], self.cfg[0x3E], self.cfg[0x3F]]));
        }
        if let Some(&(_, mask)) = self.read_only.iter().find(|&&(g, _)| usize::from(g) == r) {
            v = (v & !mask) | (self.read(r as u32) & mask);
        }
        if let Some(m) = self.measurements.iter().find(|m| usize::from(m.reg) == r) {
            if v & m.run != 0 {
                v = (v & !(m.counter | m.result)) | (m.value & m.result);
            }
        }
        self.cfg[r..r + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Memory window `n` as software assigned it: (base, size); `None` for
    /// an I/O register, one not implemented, or one still at zero.
    pub fn memory_window(&self, n: usize) -> Option<(u32, u32)> {
        let size = self.bar_size[n];
        let v = self.read(0x10 + 4 * n as u32);
        let base = v & !0xF;
        (size != 0 && v & 1 == 0 && base != 0).then_some((base, size))
    }

    /// The expansion ROM window while its decode is enabled: (base, size).
    /// I/O window `n` as software assigned it: (PCI I/O address, size);
    /// `None` for a memory register, one not implemented, or one at zero.
    pub fn io_window(&self, n: usize) -> Option<(u32, u32)> {
        let size = self.bar_size[n];
        let v = self.read(0x10 + 4 * n as u32);
        let base = v & !3;
        (size != 0 && v & 1 != 0 && base != 0).then_some((base, size))
    }

    pub fn rom_window(&self) -> Option<(u32, u32)> {
        let v = self.read(0x30);
        let base = v & 0xFFFF_F800;
        (self.rom_size != 0 && v & 1 != 0 && base != 0).then_some((base, self.rom_size))
    }
}

/// What a card in a PCI slot does. Registers are little-endian 32-bit
/// words, as on the PCI bus; [`PciSlots`] turns the processor's loads and
/// stores (bytes in address order) into them.
pub trait PciCard {
    /// The card's configuration space (function 0).
    fn config(&self) -> &PciFunction;
    fn config_mut(&mut self) -> &mut PciFunction;
    /// How many functions the card has (one, but for a card of several
    /// chips that each answer as a function: the Voodoo5).
    fn functions(&self) -> u8 {
        1
    }
    /// Function `f`'s configuration space.
    fn function(&self, f: u8) -> Option<&PciFunction> {
        (f == 0).then(|| self.config())
    }
    fn function_mut(&mut self, f: u8) -> Option<&mut PciFunction> {
        if f == 0 {
            Some(self.config_mut())
        } else {
            None
        }
    }
    /// A read of the word at `off` (a multiple of 4) in memory window
    /// `bar`: function 0's base address register `bar`, or function
    /// `f`'s register `n` as `8 * f + n`.
    fn read(&mut self, bar: usize, off: u32) -> u32;
    /// A read of the one byte at `off` in memory window `bar`. A card whose
    /// registers change when read (a status byte cleared, a FIFO emptied)
    /// overrides it, so a byte load leaves the word's other bytes alone.
    fn read_byte(&mut self, bar: usize, off: u32) -> u8 {
        (self.read(bar, off & !3) >> (8 * (off & 3))) as u8
    }
    /// A load of `size` bytes (2) at `off` from a register wider than a
    /// byte that is read whole (an ATA data register): its bytes in
    /// address order, the first in the high byte. `None`: the load is made
    /// of byte reads.
    fn read_wide(&mut self, _bar: usize, _off: u32, _size: u8) -> Option<u32> {
        None
    }
    /// The bus is about to read function 0's configuration space: a card
    /// whose configuration registers show live state brings them up to
    /// date.
    fn config_sync(&mut self) {}
    /// The bus stored byte `v` at offset `off` of function 0's
    /// configuration space (it is already in [`PciCard::config`]): a card
    /// with registers there that act when written does so.
    fn config_written(&mut self, _off: u8, _v: u8) {}
    /// A store into the word at `off` in memory window `bar`: the bytes
    /// `mask` selects of `le`. `ram` is guest memory, for a card whose
    /// register write starts work that reads or writes it.
    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, ram: &mut [u8]);
    /// `cycles` device cycles (7.8336 MHz) have passed; the card may read
    /// and write guest RAM as a bus master.
    fn advance(&mut self, cycles: u32, ram: &mut [u8]);
    /// The card's interrupt line (INTA#).
    fn irq(&self) -> bool;
    /// A hardware reset: the card's power-on state, configuration space
    /// included, keeping what is plugged into it. (The slot puts the
    /// expansion ROM register back afterwards.)
    fn reset(&mut self);
    /// Guest RAM the card wrote since the last call, as (start, end)
    /// ranges, for the processor's instruction cache.
    fn take_writes(&mut self) -> Vec<(u32, u32)> {
        Vec::new()
    }
    /// Whether the bus routes the card's I/O base address registers to it
    /// (through `PciSlots::io_base`). Off unless a card's drivers were
    /// seen to need it: the PCI Rage 128's Mac OS driver, given answers in
    /// I/O space, leaves the second screen at 8 bits (not looked into).
    fn io_space(&self) -> bool {
        false
    }
}

/// What a kind of card is, for profiles and their checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardInfo {
    /// The profile name (`[slots.pci]`).
    pub name: &'static str,
    pub description: &'static str,
    /// The PCI vendor and the device IDs an expansion ROM for the card may
    /// name (the first is the one the card presents).
    pub vendor: u16,
    pub devices: &'static [u16],
    /// The card does nothing useful for the Mac without its expansion ROM
    /// (the Mac OS has no driver of its own for it).
    pub needs_rom: bool,
}

impl CardInfo {
    /// Whether `rom` can be this card's expansion ROM: an Open Firmware
    /// image for one of its IDs.
    pub fn rom_fits(&self, rom: &mac_core::pci_rom::OptionRom) -> Result<(), String> {
        let Some(i) = rom.open_firmware() else {
            return Err("the ROM has no Open Firmware image (a PC card's ROM?)".into());
        };
        if i.vendor != self.vendor || !self.devices.contains(&i.device) {
            return Err(format!(
                "the ROM is for PCI {:04X}:{:04X}, not the {} ({:04X}:{})",
                i.vendor,
                i.device,
                self.name,
                self.vendor,
                self.devices
                    .iter()
                    .map(|d| format!("{d:04X}"))
                    .collect::<Vec<_>>()
                    .join("/")
            ));
        }
        Ok(())
    }
}

impl CardInfo {
    /// The first expansion ROM in `dir` (by name; see
    /// `mac_core::pci_rom::scan`) that fits this card, with its bytes.
    pub fn find_rom(&self, dir: &std::path::Path) -> Option<(std::path::PathBuf, Vec<u8>)> {
        // Of the ROMs that fit, one whose file name has the card's name
        // first (the Voodoo4's and Voodoo5's have the same PCI IDs).
        let mut fits: Vec<_> = mac_core::pci_rom::scan(dir)
            .into_iter()
            .filter(|r| r.rom.as_ref().is_ok_and(|rom| self.rom_fits(rom).is_ok()))
            .collect();
        let named = |r: &mac_core::pci_rom::ExpansionReport| {
            r.path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(self.name))
        };
        fits.sort_by_key(|r| !named(r));
        fits.into_iter()
            .next()
            .and_then(|r| Some((r.path.clone(), std::fs::read(&r.path).ok()?)))
    }

    /// The ROM file at `path` checked for this card: its bytes, or why it
    /// cannot be used.
    pub fn load_rom(&self, path: &std::path::Path) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let rom = mac_core::pci_rom::OptionRom::parse(&bytes)
            .map_err(|e| format!("{}: not a PCI expansion ROM ({e})", path.display()))?;
        self.rom_fits(&rom)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(bytes)
    }
}

/// The cards there are.
pub const CARDS: [CardInfo; 7] = [
    CardInfo {
        name: "usb",
        description: "USB card (OHCI, two ports; OPTi 82C861)",
        vendor: crate::usb_card::VENDOR,
        devices: &[crate::usb_card::DEVICE],
        needs_rom: false,
    },
    CardInfo {
        name: "scsi-53c875",
        description: "SCSI card (Symbios 53C875, needs the card's Mac expansion ROM)",
        vendor: crate::sym53c875::VENDOR,
        devices: &crate::sym53c875::DEVICES,
        needs_rom: true,
    },
    CardInfo {
        name: "rage128-pci",
        description:
            "ATI Rage 128 PCI, Mac edition (a second monitor, needs the card's Mac expansion ROM)",
        vendor: crate::rage128_pci::VENDOR,
        devices: &crate::rage128_pci::DEVICES,
        needs_rom: true,
    },
    CardInfo {
        name: "voodoo2",
        description: "3dfx Voodoo2 (3D only, on the monitor's pass-through; no ROM)",
        vendor: crate::voodoo2::VENDOR,
        devices: &[crate::voodoo2::DEVICE],
        needs_rom: false,
    },
    CardInfo {
        name: "voodoo4",
        description: "3dfx Voodoo4 4500 (VSA-100, 32 MB; a second monitor, needs its Mac ROM)",
        vendor: crate::vsa100::VENDOR,
        devices: &[crate::vsa100::DEVICE],
        needs_rom: true,
    },
    CardInfo {
        name: "voodoo5",
        description: "3dfx Voodoo5 5500 (two VSA-100, 64 MB; a second monitor, needs its Mac ROM)",
        vendor: crate::vsa100::VENDOR,
        devices: &[crate::vsa100::DEVICE],
        needs_rom: true,
    },
    CardInfo {
        name: "anubus-gfx",
        description:
            "Anubus Virtual Display (a monitor up to 5120x1440 for Mac OS 9, with a Voodoo2's 3D engine; its ROM and driver are built in)",
        vendor: crate::anubus_gfx::VENDOR,
        devices: &[crate::anubus_gfx::DEVICE],
        needs_rom: false,
    },
];

/// A card in a slot, by kind.
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Card {
    /// `usb`: an OHCI USB controller with two ports ([`UsbCard`]).
    Usb(Box<UsbCard>),
    /// `scsi-53c875`: a Symbios 53C875 SCSI host adapter.
    Scsi(Box<crate::sym53c875::Sym53c875>),
    /// `rage128-pci`: a Rage 128 PCI card.
    Rage128(Box<crate::rage128_pci::Rage128Pci>),
    /// `voodoo2`: a 3dfx Voodoo2.
    Voodoo2(Box<crate::voodoo2::Voodoo2>),
    /// `voodoo4`, `voodoo5`: a VSA-100 card.
    Vsa(Box<crate::vsa100::Vsa100>),
    /// `anubus-gfx`: the Anubus Virtual Display.
    Anubus(Box<crate::anubus_gfx::AnubusGfx>),
    /// The Blue and White G3's Ultra ATA controller, a CMD646 on the
    /// board (not a card a profile names).
    Ata(Box<crate::cmd646::Cmd646>),
}

impl Card {
    /// What [`CARDS`] says about the card named `name`.
    pub fn info(name: &str) -> Option<&'static CardInfo> {
        CARDS.iter().find(|c| c.name == name)
    }

    /// A new card by its profile name.
    pub fn by_name(name: &str) -> Option<Card> {
        match name {
            "usb" => Some(Card::Usb(Box::default())),
            "scsi-53c875" => Some(Card::Scsi(Box::default())),
            "rage128-pci" => Some(Card::Rage128(Box::default())),
            "voodoo2" => Some(Card::Voodoo2(Box::default())),
            "voodoo4" => Some(Card::Vsa(Box::new(crate::vsa100::Vsa100::new(
                crate::vsa100::Model::Voodoo4,
            )))),
            "voodoo5" => Some(Card::Vsa(Box::new(crate::vsa100::Vsa100::new(
                crate::vsa100::Model::Voodoo5,
            )))),
            "anubus-gfx" => Some(Card::Anubus(Box::default())),
            _ => None,
        }
    }

    /// The card's profile name.
    pub fn name(&self) -> &'static str {
        match self {
            Card::Usb(_) => "usb",
            Card::Scsi(_) => "scsi-53c875",
            Card::Rage128(_) => "rage128-pci",
            Card::Voodoo2(_) => "voodoo2",
            Card::Vsa(c) => match c.model {
                crate::vsa100::Model::Voodoo4 => "voodoo4",
                crate::vsa100::Model::Voodoo5 => "voodoo5",
            },
            Card::Anubus(_) => "anubus-gfx",
            Card::Ata(_) => "cmd646",
        }
    }

    pub fn card(&self) -> &dyn PciCard {
        match self {
            Card::Usb(c) => c.as_ref(),
            Card::Scsi(c) => c.as_ref(),
            Card::Rage128(c) => c.as_ref(),
            Card::Voodoo2(c) => c.as_ref(),
            Card::Vsa(c) => c.as_ref(),
            Card::Anubus(c) => c.as_ref(),
            Card::Ata(c) => c.as_ref(),
        }
    }

    pub fn card_mut(&mut self) -> &mut dyn PciCard {
        match self {
            Card::Usb(c) => c.as_mut(),
            Card::Scsi(c) => c.as_mut(),
            Card::Rage128(c) => c.as_mut(),
            Card::Voodoo2(c) => c.as_mut(),
            Card::Vsa(c) => c.as_mut(),
            Card::Anubus(c) => c.as_mut(),
            Card::Ata(c) => c.as_mut(),
        }
    }

    /// The card's USB controller, if it is one.
    pub fn ohci(&mut self) -> Option<&mut crate::ohci::Ohci> {
        match self {
            Card::Usb(c) => Some(&mut c.ohci),
            _ => None,
        }
    }

    /// The expansion ROM a card carries itself (the Anubus Virtual
    /// Display makes its own); the others' come from files.
    pub fn built_in_rom(&self) -> Option<Vec<u8>> {
        match self {
            Card::Anubus(_) => Some(crate::anubus_rom::rom()),
            _ => None,
        }
    }

    /// The Ultra ATA controller, if it is one.
    pub fn ata(&mut self) -> Option<&mut crate::cmd646::Cmd646> {
        match self {
            Card::Ata(c) => Some(c),
            _ => None,
        }
    }

    pub fn ata_ref(&self) -> Option<&crate::cmd646::Cmd646> {
        match self {
            Card::Ata(c) => Some(c),
            _ => None,
        }
    }

    /// The card's SCSI controller, if it is one.
    pub fn scsi(&mut self) -> Option<&mut crate::sym53c875::Sym53c875> {
        match self {
            Card::Scsi(c) => Some(c),
            _ => None,
        }
    }
}

/// One slot of a machine: its name (as the profile and the firmware's
/// `slot-names` give it), the device number its connector selects, and
/// the interrupt input its INTA# reaches (the machine's own numbering:
/// a Heathrow bit on the G3, an OpenPIC source on the G4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotInfo {
    pub name: &'static str,
    pub dev: u8,
    pub irq: u32,
}

/// A card in a slot, with the image behind its expansion ROM register.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Plugged {
    pub dev: u8,
    pub irq: u32,
    pub card: Card,
    /// The expansion ROM image (`None`: the card has no ROM).
    pub rom: Option<Vec<u8>>,
    /// Bytes read from the expansion ROM window, and the highest offset
    /// read (diagnostics).
    #[serde(skip)]
    pub rom_reads: u64,
    #[serde(skip)]
    pub rom_top: u32,
}

impl Plugged {
    /// Give the card's configuration space its expansion ROM register: the
    /// window covers the file and every image its header describes (a
    /// partial dump reads `FF` past its end, as erased flash would).
    fn wire_rom(&mut self) {
        let Some(rom) = &self.rom else {
            return;
        };
        let described = mac_core::pci_rom::OptionRom::parse(rom)
            .ok()
            .and_then(|r| r.images.iter().map(|i| i.offset + i.len).max())
            .unwrap_or(0);
        let len = rom.len().max(described);
        self.card.card_mut().config_mut().set_rom(len);
    }
}

/// A window of a card in a slot, as the processor addresses it (see
/// [`PciSlots::window`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    base: u32,
    size: u32,
    card: usize,
    /// The base address register, or `None` for the expansion ROM.
    bar: Option<usize>,
}

impl Window {
    /// True when `size` bytes at `pa` lie in the window.
    pub fn holds(&self, pa: u32, size: u8) -> bool {
        let off = pa.wrapping_sub(self.base);
        off < self.size && self.size - off >= u32::from(size)
    }

    /// The index in [`PciSlots::cards`] of the card the window belongs to.
    pub fn card(&self) -> usize {
        self.card
    }

    /// True when the window and the `size` bytes at `base` share an
    /// address.
    pub fn overlaps(&self, base: u32, size: u32) -> bool {
        let (a, b) = (u64::from(self.base), u64::from(base));
        a < b + u64::from(size) && b < a + u64::from(self.size)
    }
}

/// The cards in a machine's PCI slots.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct PciSlots {
    pub cards: Vec<Plugged>,
    /// Where the processor sees this bus's PCI I/O space (its address 0),
    /// for cards with I/O base address registers; `None`: not reached.
    #[serde(default)]
    pub io_base: Option<u32>,
}

impl PciSlots {
    pub fn new() -> PciSlots {
        PciSlots::default()
    }

    /// Put `card` in `slot` (replacing what was there).
    pub fn insert(&mut self, slot: SlotInfo, card: Card) {
        self.insert_with_rom(slot, card, None);
    }

    /// Put `card` in `slot` with `rom` behind its expansion ROM register.
    pub fn insert_with_rom(&mut self, slot: SlotInfo, card: Card, rom: Option<Vec<u8>>) {
        self.cards.retain(|p| p.dev != slot.dev);
        // A card that makes its own ROM has it whatever was passed.
        let rom = card.built_in_rom().or(rom);
        let mut p = Plugged {
            dev: slot.dev,
            irq: slot.irq,
            card,
            rom,
            rom_reads: 0,
            rom_top: 0,
        };
        p.wire_rom();
        self.cards.push(p);
    }

    /// The card in `slot`'s device number, if any.
    pub fn card(&mut self, dev: u8) -> Option<&mut Card> {
        self.cards
            .iter_mut()
            .find(|p| p.dev == dev)
            .map(|p| &mut p.card)
    }

    /// The card at device number `dev`, to look at.
    pub fn card_ref(&self, dev: u8) -> Option<&Card> {
        self.cards.iter().find(|p| p.dev == dev).map(|p| &p.card)
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// The first display card in the slots (a PCI Rage 128), the screen
    /// beside the machine's own.
    pub fn display_card(&self) -> Option<&crate::rage128_pci::Rage128Pci> {
        self.cards.iter().find_map(|p| match &p.card {
            Card::Rage128(r) => Some(r.as_ref()),
            _ => None,
        })
    }

    /// The second screen: the first display card in the slots (a Rage 128
    /// or a VSA-100), its picture into `out`: `None` without one, `Some(None)`
    /// while it shows nothing.
    pub fn second_screen(&self, out: &mut Vec<u32>) -> Option<Option<(u32, u32)>> {
        self.nth_screen(0, out)
    }

    /// How many display cards are in the slots (what [`PciSlots::nth_screen`]
    /// counts).
    pub fn screens(&self) -> usize {
        self.cards
            .iter()
            .filter(|p| matches!(p.card, Card::Rage128(_) | Card::Vsa(_) | Card::Anubus(_)))
            .count()
    }

    /// [`PciSlots::nth_screen`] for a reader that keeps `out` between
    /// calls: `out` holds the card's picture as of `seen` (the reader's
    /// token, `u64::MAX` when it holds nothing of this card's), and only
    /// what changed since is converted. Gives the size and what changed.
    /// The Anubus Virtual Display keeps track; the other cards convert
    /// their whole picture every time.
    pub fn nth_screen_update(
        &mut self,
        n: usize,
        out: &mut Vec<u32>,
        seen: &mut u64,
    ) -> Option<Option<((u32, u32), PictureChange)>> {
        let mut screens = self
            .cards
            .iter_mut()
            .filter(|p| matches!(p.card, Card::Rage128(_) | Card::Vsa(_) | Card::Anubus(_)));
        let whole = |size: Option<(u32, u32)>, seen: &mut u64| {
            *seen = u64::MAX;
            size.map(|s| (s, PictureChange::All))
        };
        match &mut screens.nth(n)?.card {
            Card::Rage128(r) => {
                // Made on the host GPU while it holds part of the shown
                // frame (`Rage128::present_xrgb`).
                Some(whole(r.chip.present_xrgb(out), seen))
            }
            Card::Vsa(v) => Some(whole(v.frame(out), seen)),
            Card::Anubus(a) => Some(a.frame_update(out, seen)),
            _ => None,
        }
    }

    /// The `n`th display card in the slots (a Rage 128, a VSA-100 or the
    /// Anubus Virtual Display), counted from 0 in slot order, its picture
    /// into `out`: `None` without one, `Some(None)` while it shows
    /// nothing.
    pub fn nth_screen(&self, n: usize, out: &mut Vec<u32>) -> Option<Option<(u32, u32)>> {
        let mut screens = self
            .cards
            .iter()
            .filter(|p| matches!(p.card, Card::Rage128(_) | Card::Vsa(_) | Card::Anubus(_)));
        match &screens.nth(n)?.card {
            Card::Rage128(r) => Some(r.frame(out)),
            Card::Vsa(v) => Some(v.frame(out)),
            Card::Anubus(a) => Some(a.frame(out)),
            _ => None,
        }
    }

    /// A 3dfx card that has the monitor, its picture into `out` (the main
    /// screen's picture otherwise): a Voodoo2 through its pass-through
    /// while its video output is on, or a Voodoo4 or Voodoo5 while it shows
    /// full-screen 3D ([`crate::vsa100::Vsa100::shows_3d`]), whichever
    /// screen of the Mac OS's it is: a game on it is what the user is
    /// looking at, so the main window shows it.
    pub fn passthrough(&self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        self.cards.iter().find_map(|p| match &p.card {
            Card::Voodoo2(v) => v.frame(out),
            Card::Anubus(a) => a.engine().and_then(|e| e.frame(out)),
            Card::Vsa(v) if v.shows_3d() => v.frame(out),
            _ => None,
        })
    }

    /// The Voodoo2 cards and the Anubus Virtual Display's 3D engine (a
    /// Voodoo2's), by device number.
    pub fn voodoo2s(&self) -> impl Iterator<Item = (u8, &crate::voodoo2::Voodoo2)> {
        self.cards.iter().filter_map(|p| match &p.card {
            Card::Voodoo2(v) => Some((p.dev, v.as_ref())),
            Card::Anubus(a) => a.engine().map(|e| (p.dev, e)),
            _ => None,
        })
    }

    /// The Voodoo2 cards, by device number, to change.
    pub fn voodoo2s_mut(&mut self) -> impl Iterator<Item = (u8, &mut crate::voodoo2::Voodoo2)> {
        self.cards.iter_mut().filter_map(|p| match &mut p.card {
            Card::Voodoo2(v) => Some((p.dev, v.as_mut())),
            Card::Anubus(a) => a.engine_mut().map(|e| (p.dev, e)),
            _ => None,
        })
    }

    /// The 3D engines a rasteriser draws (a Voodoo2's, a Voodoo4's or
    /// Voodoo5's), by device number.
    pub fn rasterised(&self) -> impl Iterator<Item = (u8, &crate::voodoo2::Voodoo2)> {
        self.cards.iter().filter_map(|p| match &p.card {
            Card::Voodoo2(v) => Some((p.dev, v.as_ref())),
            Card::Anubus(a) => a.engine().map(|e| (p.dev, e)),
            Card::Vsa(c) => Some((p.dev, c.engine())),
            _ => None,
        })
    }

    /// Draw the 3D engines of the 3dfx cards (all, or the one at `dev`)
    /// with `backend` from now on; one that cannot have it draws on the
    /// CPU, saying why. With `note`, a card left on the CPU without a
    /// reason of its own keeps that one.
    pub fn choose_raster(
        &mut self,
        dev: Option<u8>,
        backend: crate::voodoo2::raster::RasterBackend,
        note: Option<&String>,
    ) {
        for p in self
            .cards
            .iter_mut()
            .filter(|p| dev.is_none_or(|d| d == p.dev))
        {
            match &mut p.card {
                Card::Voodoo2(v) => {
                    v.choose_raster(backend);
                    if v.raster_note.is_none() {
                        v.raster_note = note.cloned();
                    }
                }
                Card::Anubus(a) => {
                    if let Some(v) = a.engine_mut() {
                        v.choose_raster(backend);
                        if v.raster_note.is_none() {
                            v.raster_note = note.cloned();
                        }
                    }
                }
                Card::Vsa(c) => {
                    c.choose_raster(backend);
                    if c.raster_note().is_none() {
                        c.keep_raster_note(note.cloned());
                    }
                }
                _ => {}
            }
        }
    }

    /// Before a state is saved: what a 3dfx card's GPU rasteriser drew,
    /// brought into the card's own copy (its buffers, or a VSA-100's
    /// memory).
    pub fn sync_rasterisers(&mut self) {
        for p in &mut self.cards {
            match &mut p.card {
                Card::Voodoo2(v) => v.sync_raster(),
                Card::Anubus(a) => {
                    if let Some(v) = a.engine_mut() {
                        v.sync_raster();
                    }
                }
                Card::Vsa(c) => c.sync_raster(),
                Card::Rage128(r) => r.chip.sync_3d(),
                _ => {}
            }
        }
    }

    /// Before the Rage 128 cards' pictures are read without
    /// [`PciSlots::nth_screen_update`] (which does this itself): what the
    /// host GPU drew into their shown frames, into their video RAM.
    pub fn sync_displays(&mut self) {
        for p in &mut self.cards {
            if let Card::Rage128(r) = &mut p.card {
                r.chip.sync_display();
            }
        }
    }

    fn rage128s(&mut self) -> impl Iterator<Item = &mut crate::rage128::Rage128> {
        self.cards.iter_mut().filter_map(|p| match &mut p.card {
            Card::Rage128(r) => Some(r.chip.as_mut()),
            _ => None,
        })
    }

    /// What draws the 3D of the Rage 128 cards in the slots
    /// ([`crate::r128_3d`]): the host GPU, which then holds a mirror of a
    /// card's video RAM, or the CPU. The GPU is taken at a card's first
    /// 3D draw; one that cannot be had leaves the CPU drawing, with the
    /// reason in the chip's `gpu3d_note`.
    pub fn choose_rage128_3d(&mut self, b: crate::radeon_raster::Radeon3dBackend) {
        for r in self.rage128s() {
            r.want_3d(b);
        }
    }

    /// `RADEON_3D`'s choice for the Rage 128 cards: true when the
    /// variable is set.
    pub fn choose_rage128_3d_from_env(&mut self) -> bool {
        let Some((b, text)) = crate::radeon_raster::Radeon3dBackend::from_env() else {
            return false;
        };
        for r in self.rage128s() {
            match b {
                Some(b) => r.want_3d(b),
                None => r.gpu3d_note = Some(format!("RADEON_3D={text} is not cpu or gpu")),
            }
        }
        true
    }

    /// The first Rage 128 card's 3D backend (the GPU too while it waits
    /// for the first draw) and, when the GPU was asked for and is not
    /// used, why: `None` without such a card.
    pub fn rage128_3d(&self) -> Option<(crate::radeon_raster::Radeon3dBackend, Option<String>)> {
        self.display_card()
            .map(|r| (r.chip.wanted_3d(), r.chip.gpu3d_note.clone()))
    }

    /// After a save state is loaded into these slots in place of `old`:
    /// each 3dfx card draws with what the one in the same slot drew with
    /// (a rasteriser is not part of a state, and a loaded card would
    /// otherwise draw on the CPU).
    pub fn adopt_rasterisers(&mut self, old: &PciSlots) {
        type Was = (u8, crate::voodoo2::raster::RasterBackend, Option<String>);
        let before: Vec<Was> = old
            .rasterised()
            .map(|(dev, v)| (dev, v.raster_backend(), v.raster_note.clone()))
            .collect();
        for (dev, b, note) in &before {
            // (Why the old card was on the CPU still holds.)
            self.choose_raster(Some(*dev), *b, note.as_ref());
        }
        // A Rage 128 draws its 3D with what the one in its slot did.
        for p in &mut self.cards {
            let was = old.cards.iter().find(|o| o.dev == p.dev);
            if let (Card::Rage128(r), Some(Card::Rage128(o))) = (&mut p.card, was.map(|o| &o.card))
            {
                r.chip.want_3d(o.chip.wanted_3d());
                r.chip.gpu3d_note.clone_from(&o.chip.gpu3d_note);
            }
        }
    }

    /// The configuration space a type 0 cycle to `dev` reaches (function
    /// 0).
    pub fn function(&mut self, dev: u8) -> Option<&mut PciFunction> {
        self.card(dev).map(|c| c.card_mut().config_mut())
    }

    /// The configuration space of function `func` of the card at `dev`.
    pub fn function_of(&mut self, dev: u8, func: u8) -> Option<&mut PciFunction> {
        self.card(dev).and_then(|c| c.card_mut().function_mut(func))
    }

    /// The card window `pa` falls in, for [`PciSlots::read_in`] and
    /// [`PciSlots::write_in`]. It stays the window of every address it
    /// [`Window::holds`] until a configuration register of some device
    /// changes (a base address, a command bit), a card is put in or taken
    /// out, or the I/O base moves: a machine that keeps one must drop it
    /// then.
    pub fn window(&self, pa: u32) -> Option<Window> {
        let (card, bar, off, size) = self.decode_sized(pa)?;
        Some(Window {
            base: pa - off,
            size,
            card,
            bar,
        })
    }

    /// Which card window `pa` falls in: (card index, window), where the
    /// window is a base address register or `None` for the expansion ROM;
    /// with the offset in it.
    fn decode(&self, pa: u32) -> Option<(usize, Option<usize>, u32)> {
        self.decode_sized(pa).map(|(i, bar, off, _)| (i, bar, off))
    }

    /// [`PciSlots::decode`], with the window's size.
    fn decode_sized(&self, pa: u32) -> Option<(usize, Option<usize>, u32, u32)> {
        for (i, p) in self.cards.iter().enumerate() {
            let card = p.card.card();
            let cfg = card.config();
            let more = (1..card.functions()).filter_map(|f| Some((f, card.function(f)?)));
            for (f, cfg) in std::iter::once((0, cfg)).chain(more.clone()) {
                for n in 0..6 {
                    if let Some((base, size)) = cfg.memory_window(n) {
                        if pa.wrapping_sub(base) < size {
                            return Some((i, Some(8 * usize::from(f) + n), pa - base, size));
                        }
                    }
                }
            }
            if let Some((base, size)) = cfg.rom_window() {
                if pa.wrapping_sub(base) < size {
                    return Some((i, None, pa - base, size));
                }
            }
            if let Some(io) = self.io_base.filter(|_| card.io_space()) {
                let a = pa.wrapping_sub(io);
                // A card's functions may share one I/O window, software
                // turning their I/O decoding (command bit 0) on one at a
                // time: another function answers while function 0's is
                // off and its own is on.
                let enabled = |c: &PciFunction| c.read(4) & 1 != 0;
                let others = more.filter(|(_, c)| enabled(c) && !enabled(cfg));
                for (f, cfg) in others.chain(std::iter::once((0, cfg))) {
                    for n in 0..6 {
                        if let Some((base, size)) = cfg.io_window(n) {
                            if a.wrapping_sub(base) < size {
                                return Some((i, Some(8 * usize::from(f) + n), a - base, size));
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// A load of `size` bytes (1, 2 or 4) at `pa`, as the processor sees
    /// it (the bytes in address order, big-endian); `None` when no card
    /// window is there. An aligned word is one word read of the card;
    /// smaller loads go a byte at a time ([`PciCard::read_byte`]).
    pub fn read(&mut self, pa: u32, size: u8) -> Option<u32> {
        let (i, bar, off) = self.decode(pa)?;
        Some(self.read_at(i, bar, off, size))
    }

    /// [`PciSlots::read`] at an address `w` holds, without looking the
    /// window up again.
    pub fn read_in(&mut self, w: Window, pa: u32, size: u8) -> u32 {
        self.read_at(w.card, w.bar, pa - w.base, size)
    }

    fn read_at(&mut self, i: usize, bar: Option<usize>, off: u32, size: u8) -> u32 {
        let p = &mut self.cards[i];
        // An aligned word is one read of the card's word (a register read
        // once, as the bus does it); smaller loads read their bytes alone.
        if let (Some(n), 4, 0) = (bar, size, off & 3) {
            return p.card.card_mut().read(n, off).swap_bytes();
        }
        if let (Some(n), 2) = (bar, size) {
            if let Some(v) = p.card.card_mut().read_wide(n, off, size) {
                return v;
            }
        }
        let mut v = 0;
        for k in 0..u32::from(size) {
            let o = off.wrapping_add(k);
            let b = match bar {
                Some(n) => p.card.card_mut().read_byte(n, o),
                None => {
                    p.rom_reads += 1;
                    p.rom_top = p.rom_top.max(o);
                    p.rom
                        .as_ref()
                        .and_then(|r| r.get(o as usize))
                        .copied()
                        .unwrap_or(0xFF)
                }
            };
            v = v << 8 | u32::from(b);
        }
        v
    }

    /// A store of `size` bytes at `pa` (`v` as the processor holds it);
    /// false when no card window is there. Stores to an expansion ROM are
    /// dropped.
    pub fn write(&mut self, pa: u32, v: u32, size: u8, ram: &mut [u8]) -> bool {
        let Some((i, bar, off)) = self.decode(pa) else {
            return false;
        };
        self.write_at(i, bar, off, v, size, ram);
        true
    }

    /// [`PciSlots::write`] at an address `w` holds, without looking the
    /// window up again.
    pub fn write_in(&mut self, w: Window, pa: u32, v: u32, size: u8, ram: &mut [u8]) {
        self.write_at(w.card, w.bar, pa - w.base, v, size, ram);
    }

    fn write_at(
        &mut self,
        i: usize,
        bar: Option<usize>,
        off: u32,
        v: u32,
        size: u8,
        ram: &mut [u8],
    ) {
        let Some(n) = bar else {
            return;
        };
        let card = self.cards[i].card.card_mut();
        // An aligned word is the word's four bytes in memory order (what
        // the loop below makes of it): a 3D card's command stream.
        if size == 4 && off & 3 == 0 {
            card.write(n, off, v.swap_bytes(), !0, ram);
            return;
        }
        // The bytes of one word together (a store does not cross a word in
        // the windows the drivers use).
        let (mut le, mut mask) = (0, 0);
        for k in 0..u32::from(size) {
            let byte = (v >> (8 * (u32::from(size) - 1 - k))) & 0xFF;
            let pos = 8 * ((off + k) & 3);
            le |= byte << pos;
            mask |= 0xFF << pos;
        }
        card.write(n, off & !3, le, mask, ram);
    }

    /// Give each card `cycles` device cycles.
    pub fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        for p in &mut self.cards {
            p.card.card_mut().advance(cycles, ram);
        }
    }

    /// Each card's interrupt input and level.
    pub fn irqs(&self) -> impl Iterator<Item = (u32, bool)> + '_ {
        self.cards.iter().map(|p| (p.irq, p.card.card().irq()))
    }

    /// The Anubus Virtual Display in the slots (the first, if several).
    pub fn anubus(&mut self) -> Option<&mut crate::anubus_gfx::AnubusGfx> {
        self.cards.iter_mut().find_map(|p| match &mut p.card {
            Card::Anubus(a) => Some(a.as_mut()),
            _ => None,
        })
    }

    /// A guest driver's call into the Anubus Virtual Display
    /// ([`crate::anubus_rom::CALL`]): `gpr` the processor's general
    /// registers, `mem` the caller's memory. False without the card.
    pub fn anubus_call(
        &mut self,
        mem: &mut dyn crate::anubus_ndrv::GuestMem,
        gpr: &mut [u32; 32],
    ) -> bool {
        match self.anubus() {
            Some(card) => {
                card.guest_call(mem, gpr);
                true
            }
            None => false,
        }
    }

    /// Guest RAM the cards wrote since the last call.
    pub fn take_writes(&mut self) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for p in &mut self.cards {
            out.extend(p.card.card_mut().take_writes());
        }
        out
    }

    /// A hardware reset of every card (each keeps its ROM).
    pub fn reset(&mut self) {
        for p in &mut self.cards {
            p.card.card_mut().reset();
            p.wire_rom();
        }
    }
}

/// What changed in a picture since a reader last took it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureChange {
    /// Nothing: the reader's copy is the picture.
    Same,
    /// Only rows `.0` to `.1` (the second not included) (the picture's size and format are the same).
    Rows(u32, u32),
    /// Anything, or everything.
    All,
}

/// A picture's record of what changed in it, for one reader that keeps a
/// copy between frames. The owner notes changes ([`ChangeLog::span`],
/// [`ChangeLog::all`]); the reader holds a token (`seen`, `u64::MAX` for
/// "nothing of this picture") and [`ChangeLog::take`] tells it what
/// changed since the picture that token stands for. A reader whose token
/// is not the last one handed out (a second reader, a new log after a
/// state was loaded) is told everything changed, so a wrong answer is
/// always on the side of converting too much.
#[derive(Clone, Debug)]
pub struct ChangeLog {
    /// Changes whenever the picture does.
    serial: u64,
    /// The serial the span has been gathered since.
    from: u64,
    span: Option<(u32, u32)>,
    all: bool,
}

impl Default for ChangeLog {
    fn default() -> Self {
        ChangeLog::new()
    }
}

impl ChangeLog {
    /// A log none of whose tokens another log gives out (each starts a
    /// range of its own), with everything changed.
    pub fn new() -> ChangeLog {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed) << 40;
        ChangeLog {
            serial,
            from: serial,
            span: None,
            all: true,
        }
    }

    /// `lo..hi` changed (rows, or bytes: the owner's unit).
    pub fn span(&mut self, lo: u32, hi: u32) {
        if lo >= hi {
            return;
        }
        self.serial += 1;
        self.span = Some(match self.span {
            Some((a, b)) => (a.min(lo), b.max(hi)),
            None => (lo, hi),
        });
    }

    /// Anything may have changed.
    pub fn all(&mut self) {
        self.serial += 1;
        self.all = true;
    }

    /// A change a source reported, noted here.
    pub fn note(&mut self, c: PictureChange) {
        match c {
            PictureChange::Same => {}
            PictureChange::Rows(a, b) => self.span(a, b),
            PictureChange::All => self.all(),
        }
    }

    /// What changed since the picture `seen` stands for (as
    /// [`PictureChange::Rows`] in the owner's unit); `seen` then stands
    /// for the picture as it is now.
    pub fn take(&mut self, seen: &mut u64) -> PictureChange {
        let c = if *seen == self.serial {
            PictureChange::Same
        } else if *seen == self.from && !self.all {
            match self.span {
                Some((a, b)) => PictureChange::Rows(a, b),
                None => PictureChange::Same,
            }
        } else {
            PictureChange::All
        };
        self.span = None;
        self.all = false;
        self.from = self.serial;
        *seen = self.serial;
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_expansion_rom_register_sizes_and_enables_its_window() {
        let mut f = PciFunction::new(0x1234, 0x5678, 0x02_0000, 0);
        // No ROM: the register reads zero whatever is written.
        f.write(0x30, 0xFFFF_F800);
        assert_eq!(f.read(0x30), 0);
        assert_eq!(f.rom_window(), None);
        // A 40 KB image: a 64 KB window; sizing reads back the mask.
        f.set_rom(40 * 1024);
        f.write(0x30, 0xFFFF_F800);
        assert_eq!(f.read(0x30), 0xFFFF_0000);
        f.write(0x30, 0x9000_0000);
        assert_eq!(f.rom_window(), None, "decode off");
        f.write(0x30, 0x9001_2345 | 1);
        assert_eq!(f.read(0x30), 0x9001_0001);
        assert_eq!(f.rom_window(), Some((0x9001_0000, 0x1_0000)));
    }

    #[test]
    fn a_memory_window_needs_an_address() {
        let mut f = PciFunction::new(0x1234, 0x5678, 0x02_0000, 0);
        f.set_bar(0, 0x1000, 0);
        f.set_bar(1, 0x100, 1);
        assert_eq!(f.memory_window(0), None);
        f.write(0x10, 0xFFFF_FFFF);
        assert_eq!(f.read(0x10), 0xFFFF_F000);
        f.write(0x10, 0x8100_0000);
        f.write(0x14, 0x400);
        assert_eq!(f.memory_window(0), Some((0x8100_0000, 0x1000)));
        assert_eq!(f.memory_window(1), None, "an I/O register");
    }

    #[test]
    fn a_card_answers_at_its_slot_and_in_its_window() {
        let mut s = PciSlots::new();
        let slot = SlotInfo {
            name: "A1",
            dev: 0x0D,
            irq: 23,
        };
        s.insert(slot, Card::by_name("usb").expect("a card"));
        assert!(s.function(0x0E).is_none());
        let f = s.function(0x0D).expect("the card");
        assert_eq!(f.read(0), 0xC861_1045);
        assert_eq!(f.read(8) >> 8, 0x0C_0310);
        f.write(0x10, 0x8100_0000);
        // HcRevision, little-endian, read by bytes and as a word.
        assert_eq!(s.read(0x8100_0000, 4), Some(0x1000_0000));
        assert_eq!(s.read(0x8100_0000, 1), Some(0x10));
        assert_eq!(s.read(0x8100_1000, 4), None);
        // HcHCCA through a byte-reversed word store, as `stwbrx` makes it.
        assert!(s.write(0x8100_0018, 0x0050_0100, 4, &mut []));
        assert_eq!(s.read(0x8100_0018, 4), Some(0x0050_0100));
        assert_eq!(s.irqs().collect::<Vec<_>>(), vec![(23, false)]);
    }

    /// The display cards are screens in slot order; a card that is no
    /// display is passed over. The Anubus Virtual Display brings its own
    /// expansion ROM, whatever file is offered.
    #[test]
    fn display_cards_are_screens_in_slot_order() {
        let mut s = PciSlots::new();
        let slot = |name, dev| SlotInfo { name, dev, irq: 23 };
        let mut out = Vec::new();
        assert_eq!(s.second_screen(&mut out), None);
        s.insert(slot("2", 0x12), Card::by_name("usb").expect("a card"));
        assert_eq!(s.nth_screen(0, &mut out), None);
        s.insert_with_rom(
            slot("3", 0x13),
            Card::by_name("anubus-gfx").expect("a card"),
            Some(vec![0xFF; 64]),
        );
        s.insert(slot("4", 0x1A), Card::by_name("voodoo4").expect("a card"));
        // Neither shows a picture yet.
        assert_eq!(s.second_screen(&mut out), Some(None));
        assert_eq!(s.nth_screen(1, &mut out), Some(None));
        assert_eq!(s.nth_screen(2, &mut out), None);
        // The first is the Anubus card: turned on, it is the picture.
        let a = s.anubus().expect("the card");
        a.set_enabled(true);
        assert_eq!(s.nth_screen(0, &mut out), Some(Some((640, 480))));
        assert_eq!(s.nth_screen(1, &mut out), Some(None));
        // Its ROM is its own: the address register sizes 4 KB, and the
        // image is the one the card makes.
        let f = s.function(0x13).expect("the card");
        f.write(0x30, 0xFFFF_F800);
        assert_eq!(f.read(0x30), 0xFFFF_F000);
        assert_eq!(
            Card::by_name("anubus-gfx").unwrap().built_in_rom(),
            Some(crate::anubus_rom::rom())
        );
        assert_eq!(Card::by_name("usb").unwrap().built_in_rom(), None);
    }

    /// The Anubus Virtual Display's 3D engine: a Voodoo2's chips as the
    /// card's second function, with a window of its own; its registers,
    /// fills and swaps work through that window, its picture has the
    /// monitor while its video is on, a rasteriser is chosen for it like
    /// any 3dfx card's, and all of it is in a saved state and stays
    /// through a reset.
    #[test]
    fn the_anubus_displays_3d_engine_is_a_voodoo2_as_its_second_function() {
        use crate::voodoo2::raster::RasterBackend;
        use crate::voodoo2::reg;
        let slot = SlotInfo {
            name: "4",
            dev: 0x1A,
            irq: 23,
        };
        // Without it: one function, a single-function header, no engine.
        let mut s = PciSlots::new();
        s.insert(slot, Card::by_name("anubus-gfx").expect("a card"));
        assert!(s.function_of(0x1A, 1).is_none());
        assert_eq!(s.function(0x1A).unwrap().read(0x0C) >> 16 & 0xFF, 0);
        assert_eq!(s.rasterised().count(), 0);
        fn card(s: &mut PciSlots) -> &mut crate::anubus_gfx::AnubusGfx {
            match s.card(0x1A) {
                Some(Card::Anubus(a)) => a,
                _ => panic!("the card"),
            }
        }
        assert_eq!(card(&mut s).read(8, 0), 0, "no engine, no registers");
        // With it: function 1 is a Voodoo2 (121A:0002, a 16 MB window), and
        // function 0 says the card has several functions and is still the
        // display.
        let mut c = Card::by_name("anubus-gfx").expect("a card");
        let Card::Anubus(a) = &mut c else {
            panic!("the card");
        };
        a.set_3d(true);
        // 16 MB of texture memory a TMU, or what it is given.
        let tex = |a: &crate::anubus_gfx::AnubusGfx| a.engine().map(|e| e.tex_bytes() >> 20);
        assert_eq!(tex(a), Some(16));
        a.set_3d_texture_memory(32);
        assert_eq!(tex(a), Some(32));
        a.set_3d_texture_memory(crate::anubus_gfx::ENGINE_TEX_MB);
        let mut s = PciSlots::new();
        s.insert(slot, c);
        let f0 = s.function(0x1A).unwrap();
        assert_eq!(f0.read(0), 0x4758_414E);
        assert_eq!(f0.read(0x0C) >> 16 & 0xFF, 0x80, "multi-function");
        let f1 = s.function_of(0x1A, 1).expect("the 3D function");
        assert_eq!(f1.read(0), 0x0002_121A);
        f1.write(0x10, u32::MAX);
        assert_eq!(f1.read(0x10) & !0xF, 0xFF00_0000, "16 MB");
        assert!(s.function_of(0x1A, 2).is_none());
        // The bus finds the engine's window beside the card's own two.
        s.function(0x1A).unwrap().write(0x10, 0x8000_0000);
        s.function(0x1A).unwrap().write(0x04, 2);
        let f1 = s.function_of(0x1A, 1).unwrap();
        f1.write(0x10, 0x9000_0000);
        f1.write(0x04, 2);
        // initEnable: the fbiInit registers may be written.
        f1.write(0x40, 1);
        let w = s.window(0x9000_0000 + 0x210).expect("the engine's window");
        assert_eq!((w.base, w.size, w.bar), (0x9000_0000, 16 << 20, Some(8)));
        let w = s.window(0x8000_0040).expect("the frame buffer");
        assert_eq!(w.bar, Some(0));
        // Video on at 640x480, a fill of the back buffer in red, a swap.
        let reg_w = |s: &mut PciSlots, i: usize, v: u32| {
            card(s).write(8, (i * 4) as u32, v, !0, &mut []);
        };
        let mut out = Vec::new();
        assert_eq!(s.passthrough(&mut out), None, "the video is off");
        reg_w(&mut s, reg::FBI_INIT0, 1);
        reg_w(&mut s, reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
        reg_w(&mut s, reg::CLIP_LEFT_RIGHT, 640);
        reg_w(&mut s, reg::CLIP_LOWY_HIGHY, 480);
        reg_w(&mut s, reg::COLOR1, 0x00FF_0000);
        reg_w(&mut s, reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
        reg_w(&mut s, reg::FASTFILL_CMD, 0);
        assert_eq!(s.passthrough(&mut out), Some((640, 480)));
        assert_eq!(out[0], 0, "the front buffer");
        reg_w(&mut s, reg::SWAPBUFFER_CMD, 1);
        assert_eq!(s.passthrough(&mut out), Some((640, 480)));
        assert_eq!((out[0], out[640 * 479 + 639]), (0xFF_0000, 0xFF_0000));
        let e = card(&mut s).engine().expect("the engine");
        assert_eq!((e.fills, e.swaps), (1, 1));
        assert_eq!(card(&mut s).read(8, (reg::STATUS * 4) as u32) >> 10 & 3, 1);
        // The display itself is untouched by all that.
        card(&mut s).set_enabled(true);
        assert_eq!(s.nth_screen(0, &mut out), Some(Some((640, 480))));
        assert!(out.iter().all(|&p| p == 0));
        // It is one of the machine's 3D engines: listed, and given a
        // rasteriser like a 3dfx card's.
        assert_eq!(s.rasterised().map(|(d, _)| d).collect::<Vec<_>>(), [0x1A]);
        assert_eq!(s.voodoo2s().count(), 1);
        s.choose_raster(None, RasterBackend::GpuCompute, None);
        let (_, v) = s.voodoo2s().next().unwrap();
        let (want, note) = (v.raster_backend(), v.raster_note.clone());
        assert!(
            want == RasterBackend::GpuCompute || note.is_some(),
            "on the GPU, or saying why not"
        );
        // A saved state holds the engine with its buffers; the loaded card
        // shows the same picture, and draws with what the old one did.
        s.sync_rasterisers();
        let state = postcard::to_stdvec(&s).unwrap();
        let mut loaded: PciSlots = postcard::from_bytes(&state).unwrap();
        loaded.adopt_rasterisers(&s);
        assert_eq!(loaded.passthrough(&mut out), Some((640, 480)));
        assert_eq!(out[640 * 100 + 7], 0xFF_0000);
        let (_, v) = loaded.voodoo2s().next().unwrap();
        assert_eq!((v.raster_backend(), &v.raster_note), (want, &note));
        assert_eq!((v.fills, v.swaps), (1, 1));
        assert_eq!(
            postcard::to_stdvec(&loaded).unwrap(),
            state,
            "the same again"
        );
        // A card without the engine round trips as one without.
        let mut plain = PciSlots::new();
        plain.insert(slot, Card::by_name("anubus-gfx").expect("a card"));
        let bytes = postcard::to_stdvec(&plain).unwrap();
        let mut back: PciSlots = postcard::from_bytes(&bytes).unwrap();
        assert!(card(&mut back).engine().is_none());
        // A reset: the engine is still the card's second function, its
        // video off and its counters zero, on the same rasteriser.
        card(&mut loaded).reset();
        assert_eq!(loaded.passthrough(&mut out), None);
        let f0 = loaded.function(0x1A).unwrap();
        assert_eq!(f0.read(0x0C) >> 16 & 0xFF, 0x80);
        let (_, v) = loaded.voodoo2s().next().unwrap();
        assert_eq!((v.fills, v.swaps, v.raster_backend()), (0, 0, want));
        assert_eq!(v.tex_bytes(), 16 << 20, "the memory is the card's");
        // And taken away again.
        card(&mut loaded).set_3d(false);
        assert!(loaded.function_of(0x1A, 1).is_none());
        assert_eq!(loaded.function(0x1A).unwrap().read(0x0C) >> 16 & 0xFF, 0);
    }

    /// A reader that keeps its copy is told what changed since it took the
    /// picture; any other reader, everything.
    #[test]
    fn a_change_log_tells_its_reader_what_changed() {
        let mut log = ChangeLog::new();
        let mut seen = u64::MAX;
        assert_eq!(log.take(&mut seen), PictureChange::All, "the first take");
        assert_eq!(log.take(&mut seen), PictureChange::Same);
        log.span(10, 12);
        log.span(40, 41);
        log.span(5, 5);
        assert_eq!(log.take(&mut seen), PictureChange::Rows(10, 41));
        assert_eq!(log.take(&mut seen), PictureChange::Same);
        log.span(1, 2);
        log.all();
        assert_eq!(log.take(&mut seen), PictureChange::All);
        log.note(PictureChange::Same);
        assert_eq!(log.take(&mut seen), PictureChange::Same);
        log.note(PictureChange::Rows(3, 4));
        // A second reader has not seen what the first has.
        let mut other = u64::MAX;
        assert_eq!(log.take(&mut other), PictureChange::All);
        log.span(7, 8);
        assert_eq!(
            log.take(&mut seen),
            PictureChange::All,
            "rows 3-4 were missed"
        );
        // Another log's token means nothing to this one.
        let mut new = ChangeLog::new();
        assert_eq!(new.take(&mut seen), PictureChange::All);
        assert_eq!(log.take(&mut seen), PictureChange::All);
    }

    /// The Anubus card's picture is converted only when it changed; a
    /// Voodoo4 or Voodoo5 showing full-screen 3D has the monitor, as a
    /// Voodoo2 has through its pass-through, and gives it back.
    #[test]
    fn an_unchanged_screen_is_not_converted_and_a_voodoo_in_3d_has_the_monitor() {
        use crate::vsa100::io;
        let mut s = PciSlots::new();
        let slot = |name, dev| SlotInfo { name, dev, irq: 23 };
        s.insert(
            slot("2", 0x12),
            Card::by_name("anubus-gfx").expect("a card"),
        );
        s.insert(slot("4", 0x1A), Card::by_name("voodoo5").expect("a card"));
        assert_eq!(s.screens(), 2);
        let (mut out, mut seen) = (Vec::new(), u64::MAX);
        assert_eq!(s.nth_screen_update(0, &mut out, &mut seen), Some(None));
        s.anubus().expect("the card").set_enabled(true);
        let size = (640, 480);
        assert_eq!(
            s.nth_screen_update(0, &mut out, &mut seen),
            Some(Some((size, PictureChange::All)))
        );
        // Nothing written: nothing converted (the sentinel stays).
        out[5] = 0xDEAD;
        assert_eq!(
            s.nth_screen_update(0, &mut out, &mut seen),
            Some(Some((size, PictureChange::Same)))
        );
        assert_eq!(out[5], 0xDEAD);
        // A store in row 2: that row alone.
        let Some(Card::Anubus(a)) = s.card(0x12) else {
            panic!("the card");
        };
        a.write(0, 640 * 2 + 8, 0xFF, 0xFF, &mut []);
        assert_eq!(
            s.nth_screen_update(0, &mut out, &mut seen),
            Some(Some((size, PictureChange::Rows(2, 3))))
        );
        assert_eq!((out[5], out[640 * 2 + 8]), (0xDEAD, 0xFF_FFFF));
        // The Voodoo5 is the other screen, converted whole every time.
        let mut v_seen = 7;
        assert_eq!(s.nth_screen_update(1, &mut out, &mut v_seen), Some(None));
        assert_eq!(s.nth_screen_update(2, &mut out, &mut v_seen), None);
        // Its desktop on: a screen of the Mac OS's, not the monitor's owner.
        let Some(Card::Vsa(v)) = s.card(0x1A) else {
            panic!("the card");
        };
        v.write(0, io::VID_SCREEN_SIZE, 480 << 12 | 640, !0, &mut []);
        v.write(0, io::VID_PROC_CFG, 1 | 1 << 7, !0, &mut []);
        assert!(!v.shows_3d());
        assert_eq!(s.passthrough(&mut out), None);
        assert_eq!(
            s.nth_screen_update(1, &mut out, &mut v_seen),
            Some(Some((size, PictureChange::All)))
        );
        assert_eq!(v_seen, u64::MAX);
        // The overlay alone (Glide's frames): it has the monitor.
        let Some(Card::Vsa(v)) = s.card(0x1A) else {
            panic!("the card");
        };
        v.write(0, io::VID_PROC_CFG, 1 | 1 << 8, !0, &mut []);
        assert!(v.shows_3d());
        assert_eq!(s.passthrough(&mut out), Some(size));
        // The video processor off: nothing shown, nothing taken over.
        let Some(Card::Vsa(v)) = s.card(0x1A) else {
            panic!("the card");
        };
        v.write(0, io::VID_PROC_CFG, 1 << 8, !0, &mut []);
        assert!(!v.shows_3d());
        assert_eq!(s.passthrough(&mut out), None);
    }

    /// A card's I/O base address register is reached through the bus's
    /// I/O space where the processor sees it (`io_base`): the VSA-100's
    /// VGA input status 1 (`3DA`, at `DA` in its 256-byte I/O window),
    /// which MacVoodoo's monitor detection polls; without an I/O base,
    /// nothing answers there.
    #[test]
    fn a_cards_io_registers_answer_in_the_buses_io_space() {
        let mut s = PciSlots::new();
        let slot = SlotInfo {
            name: "4",
            dev: 0x13,
            irq: 59,
        };
        s.insert(slot, Card::by_name("voodoo4").expect("a card"));
        let f = s.function(0x13).expect("the card");
        f.write(0x18, 0x400);
        assert_eq!(f.io_window(2), Some((0x400, 0x100)));
        assert_eq!(s.read(0xF200_04DA, 1), None, "no I/O space yet");
        s.io_base = Some(0xF200_0000);
        let mut seen = (false, false);
        for _ in 0..4000 {
            s.advance(37, &mut []);
            let b = s.read(0xF200_04DA, 1).expect("the card answers") & 1 != 0;
            seen = (seen.0 || b, seen.1 || !b);
        }
        assert_eq!(seen, (true, true), "the blank bit comes and goes");
        assert_eq!(s.read(0xF200_0500, 1), None, "past the window");
    }

    /// A Voodoo5's second chip is function 1 of its device: its own
    /// configuration space and windows, and the I/O window it shares with
    /// function 0, which answers there while function 0's I/O decoding is
    /// off and its own is on (as MacVoodoo's driver sets the chip up).
    #[test]
    fn a_voodoo5s_second_function_has_its_own_windows_and_shares_the_io_window() {
        let mut s = PciSlots::new();
        let slot = SlotInfo {
            name: "4",
            dev: 0x13,
            irq: 59,
        };
        s.insert(slot, Card::by_name("voodoo5").expect("a card"));
        s.io_base = Some(0xF200_0000);
        assert!(s.function_of(0x13, 2).is_none());
        let f0 = s.function_of(0x13, 0).expect("function 0");
        f0.write(0x10, 0xA000_0000);
        f0.write(0x14, 0x9000_0000);
        f0.write(0x18, 0x1000);
        f0.write(0x04, 3);
        let f1 = s.function_of(0x13, 1).expect("function 1");
        assert_eq!(f1.read(0), 0x0009_121A);
        f1.write(0x10, 0xA200_0000);
        f1.write(0x14, 0xA800_0000);
        f1.write(0x18, 0x1000);
        f1.write(0x04, 2);
        // Memory: 64 MB between the two functions' windows.
        assert!(s.write(0x9000_4000, 0x1122_3344, 4, &mut []));
        assert!(s.write(0xA800_4000, 0x5566_7788, 4, &mut []));
        assert_eq!(s.read(0x9000_4000, 4), Some(0x1122_3344));
        assert_eq!(s.read(0xA800_4000, 4), Some(0x5566_7788));
        // Registers: miscInit1 of each chip (little-endian on the bus).
        assert!(s.write(0xA000_0014, 0x0100_0000, 4, &mut []));
        assert!(s.write(0xA200_0014, 0x0200_0000, 4, &mut []));
        assert_eq!(s.read(0xA000_0014, 4), Some(0x0100_0000));
        assert_eq!(s.read(0xA200_0014, 4), Some(0x0200_0000));
        // The shared I/O window: function 0 while its I/O decoding is on.
        assert!(s.write(0xF200_1014, 0x0300_0000, 4, &mut []));
        assert_eq!(s.read(0xA000_0014, 4), Some(0x0300_0000));
        assert_eq!(s.read(0xA200_0014, 4), Some(0x0200_0000));
        // Function 0's off, function 1's on: the second chip answers.
        s.function_of(0x13, 0).unwrap().write(0x04, 2);
        s.function_of(0x13, 1).unwrap().write(0x04, 3);
        assert!(s.write(0xF200_1014, 0x0400_0000, 4, &mut []));
        assert_eq!(s.read(0xA000_0014, 4), Some(0x0300_0000));
        assert_eq!(s.read(0xA200_0014, 4), Some(0x0400_0000));
        // A Voodoo4 has one function.
        let mut s = PciSlots::new();
        s.insert(
            SlotInfo {
                name: "4",
                dev: 0x13,
                irq: 59,
            },
            Card::by_name("voodoo4").expect("a card"),
        );
        assert!(s.function_of(0x13, 1).is_none());
    }

    #[test]
    fn a_cards_rom_is_read_through_its_window_and_kept_over_a_reset() {
        // A 4 KB file whose header describes 8 KB (a partial dump).
        let mut rom =
            mac_core::pci_rom::build_open_firmware(0x1000, 0x000F, 0x01_0000, &[0xAB], 0x2000);
        rom.truncate(0x1000);
        let info = Card::info("scsi-53c875").expect("known");
        let parsed = mac_core::pci_rom::OptionRom::parse(&rom).unwrap();
        assert!(info.needs_rom);
        assert_eq!(info.rom_fits(&parsed), Ok(()));
        assert!(Card::info("usb").unwrap().rom_fits(&parsed).is_err());
        let mut s = PciSlots::new();
        let slot = SlotInfo {
            name: "B1",
            dev: 0x0E,
            irq: 24,
        };
        s.insert_with_rom(slot, Card::by_name("scsi-53c875").unwrap(), Some(rom));
        let f = s.function(0x0E).unwrap();
        // Sized by the header: 8 KB.
        f.write(0x30, 0xFFFF_F800);
        assert_eq!(f.read(0x30), 0xFFFF_E000);
        f.write(0x30, 0x9000_0001);
        assert_eq!(s.read(0x9000_0000, 2), Some(0x55AA));
        assert_eq!(s.read(0x9000_0048, 1), Some(0xAB), "the first FCode byte");
        assert_eq!(s.read(0x9000_1800, 4), Some(0xFFFF_FFFF), "past the file");
        assert!(s.write(0x9000_0000, 0, 4, &mut []), "dropped");
        assert_eq!(s.read(0x9000_0000, 1), Some(0x55));
        s.reset();
        let f = s.function(0x0E).unwrap();
        assert_eq!(f.read(0x30), 0, "the register is back at zero");
        f.write(0x30, 0xFFFF_F800);
        assert_eq!(f.read(0x30), 0xFFFF_E000, "still a ROM");
    }
}
