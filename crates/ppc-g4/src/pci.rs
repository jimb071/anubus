//! UniNorth's PCI host bridges. Each has a configuration address register
//! at `base + 0x80_0000` and a data window at `base + 0xC0_0000`, both
//! little-endian. A type 0 address (bit 0 clear) selects the device on
//! the bridge's own bus with a one-hot bit (`1 << dev`, dev 11 and up),
//! the function in bits 10-8 and the register in bits 7-2; the data window
//! is read at `+ (reg & 7)`. Type 1 addresses (other buses) find nothing.
//! The PCI bridge's slots ([`PciSlots`]) answer for their device numbers
//! after the built-in functions.

use mac_devices::pci::{PciFunction, PciSlots};

/// One host bridge and the functions on its bus.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PciHost {
    /// The configuration address as software wrote it (PCI byte order).
    pub addr: u32,
    /// (device, function, configuration space).
    pub funcs: Vec<(u8, u8, PciFunction)>,
    /// While `Some`: configuration accesses to functions that exist, as
    /// (device, register, value, write), the first 20,000 (diagnostics).
    #[serde(skip)]
    pub log: Option<Vec<(u8, u32, u32, bool)>>,
    /// The cards in the bus's slots (none on the AGP and internal buses).
    pub slots: PciSlots,
}

impl PciHost {
    pub fn new() -> PciHost {
        PciHost {
            addr: 0,
            funcs: Vec::new(),
            log: None,
            slots: PciSlots::new(),
        }
    }

    /// Add `f` at `dev.func`.
    pub fn add(&mut self, dev: u8, func: u8, f: PciFunction) {
        self.funcs.push((dev, func, f));
    }

    /// The function at `dev.func`.
    pub fn function(&mut self, dev: u8, func: u8) -> Option<&mut PciFunction> {
        if let Some(i) = self
            .funcs
            .iter()
            .position(|(d, f, _)| *d == dev && *f == func)
        {
            return Some(&mut self.funcs[i].2);
        }
        self.slots.function_of(dev, func)
    }

    /// The function and register the address register selects.
    fn target(&self) -> Option<(u8, u8, u32)> {
        let a = self.addr;
        if a & 1 != 0 {
            return None;
        }
        let sel = a >> 11;
        if sel == 0 || sel.count_ones() != 1 {
            return None;
        }
        let dev = (sel.trailing_zeros() + 11) as u8;
        Some((dev, ((a >> 8) & 7) as u8, a & 0xFC))
    }

    /// A 32-bit read of the data window (PCI byte order).
    pub fn read_data(&mut self) -> u32 {
        let Some((d, f, reg)) = self.target() else {
            return 0xFFFF_FFFF;
        };
        let Some(v) = self.function(d, f).map(|c| c.read(reg)) else {
            return 0xFFFF_FFFF;
        };
        self.note(d, reg, v, false);
        v
    }

    fn note(&mut self, dev: u8, reg: u32, v: u32, write: bool) {
        if let Some(l) = self.log.as_mut().filter(|l| l.len() < 20_000) {
            l.push((dev, reg, v, write));
        }
    }

    /// A write of the bytes of the data window that `mask` selects (PCI
    /// byte order: bit 0 of `mask` is byte 0 of the register).
    pub fn write_data(&mut self, v: u32, mask: u32) {
        if let Some((d, f, reg)) = self.target() {
            if let Some(c) = self.function(d, f) {
                let old = c.read(reg);
                c.write(reg, (old & !mask) | (v & mask));
                self.note(d, reg, (old & !mask) | (v & mask), true);
            }
        }
    }

    /// The base address register `n` of `dev.func` with its type bits
    /// cleared (0 when absent or unassigned).
    pub fn bar(&mut self, dev: u8, func: u8, n: u32) -> u32 {
        self.function(dev, func).map_or(0, |c| {
            let v = c.read(0x10 + 4 * n);
            if v & 1 != 0 {
                v & !3
            } else {
                v & !0xF
            }
        })
    }
}

impl Default for PciHost {
    fn default() -> Self {
        PciHost::new()
    }
}
