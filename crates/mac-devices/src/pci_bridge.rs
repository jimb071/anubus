//! A PCI-to-PCI bridge's configuration space (a type 1 header), as the
//! PCI-to-PCI Bridge Architecture Specification 1.1 lays it out, with the
//! identity of the DEC 21154 the Blue and White G3 has between its host
//! bridge and the bus that carries the Mac I/O chip, the ATA controller,
//! USB, FireWire and the three 33 MHz slots.
//!
//! Only what software sees through configuration cycles is here: the bus
//! numbers, the three windows (I/O, memory, prefetchable memory) and the
//! command and control words. Which cycles the bridge passes on is the
//! machine's business; it asks [`PciBridge::forwards_bus`] and the window
//! accessors.
//!
//! | offset | field | here |
//! |---|---|---|
//! | `00` | vendor, device | read-only |
//! | `04` | command, status | command bits 0-9 kept; status write-one-to-clear |
//! | `08` | revision, class `060400` | read-only |
//! | `0C` | cache line, latency, header type `01` | header type read-only |
//! | `10`, `14` | base address registers | none: read zero |
//! | `18` | primary, secondary, subordinate bus; secondary latency | kept |
//! | `1C` | I/O base and limit (4 KB units, low nibble `1`: 32-bit); secondary status | kept |
//! | `20` | memory base and limit (1 MB units, low nibble zero) | kept |
//! | `24` | prefetchable base and limit (low nibble zero: 32-bit) | kept |
//! | `28`, `2C` | prefetchable upper 32 bits | read zero |
//! | `30` | I/O base and limit, upper 16 bits | kept |
//! | `38` | expansion ROM | none: reads zero |
//! | `3C` | interrupt line, pin (none), bridge control | line and control kept |
//! | `40`-`FF` | the chip's own registers | kept as written |

/// The DEC (Intel) 21154's vendor and device IDs.
pub const DEC_21154: (u16, u16) = (0x1011, 0x0026);

/// A PCI-to-PCI bridge's configuration space.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PciBridge {
    #[serde(with = "crate::bytes")]
    pub cfg: [u8; 256],
}

impl PciBridge {
    /// A bridge with these IDs, as it is after reset: all windows closed
    /// (limit below base), every bus number zero.
    pub fn new(vendor: u16, device: u16, rev: u8) -> PciBridge {
        let mut cfg = [0u8; 256];
        cfg[0..2].copy_from_slice(&vendor.to_le_bytes());
        cfg[2..4].copy_from_slice(&device.to_le_bytes());
        cfg[8] = rev;
        cfg[9..12].copy_from_slice(&[0x00, 0x04, 0x06]);
        cfg[0x0E] = 0x01;
        // 32-bit I/O addressing.
        cfg[0x1C] = 0x01;
        cfg[0x1D] = 0x01;
        PciBridge { cfg }
    }

    /// The 21154.
    pub fn dec21154() -> PciBridge {
        PciBridge::new(DEC_21154.0, DEC_21154.1, 2)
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
        let old = self.read(reg);
        // The bits of each word software may change.
        let (mask, clear): (u32, u32) = match r {
            0x00 | 0x08 | 0x10 | 0x14 | 0x28 | 0x2C | 0x34 | 0x38 => (0, 0),
            // Command bits 0-9; the status word's error bits clear when
            // written with one.
            0x04 => (0x0000_03FF, 0xF900_0000),
            // Cache line size and latency timer; the header type is fixed.
            0x0C => (0x0000_FFFF, 0),
            0x18 => (0xFFFF_FFFF, 0),
            // I/O base and limit: the upper nibble of each; secondary
            // status as the status word.
            0x1C => (0x0000_F0F0, 0xF900_0000),
            0x20 | 0x24 => (0xFFF0_FFF0, 0),
            0x30 => (0xFFFF_FFFF, 0),
            // Interrupt line and bridge control; no interrupt pin.
            0x3C => (0xFFFF_00FF, 0),
            _ => (0xFFFF_FFFF, 0),
        };
        let v = ((old & !mask) | (v & mask)) & !(v & clear);
        self.cfg[r..r + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The bridge answers memory cycles on its primary side and passes
    /// them on (command bit 1).
    pub fn memory_enabled(&self) -> bool {
        self.cfg[0x04] & 2 != 0
    }

    /// The bridge passes I/O cycles on (command bit 0).
    pub fn io_enabled(&self) -> bool {
        self.cfg[0x04] & 1 != 0
    }

    pub fn primary(&self) -> u8 {
        self.cfg[0x18]
    }

    pub fn secondary(&self) -> u8 {
        self.cfg[0x19]
    }

    pub fn subordinate(&self) -> u8 {
        self.cfg[0x1A]
    }

    /// Does a configuration cycle for `bus` go through this bridge? Not
    /// before software has numbered the bus behind it.
    pub fn forwards_bus(&self, bus: u8) -> bool {
        self.secondary() != 0 && (self.secondary()..=self.subordinate()).contains(&bus)
    }

    /// The memory window as (first, last) address, `None` while it is
    /// closed (limit below base, as after reset).
    pub fn memory_window(&self) -> Option<(u32, u32)> {
        let base = u32::from(u16::from_le_bytes([self.cfg[0x20], self.cfg[0x21]]) & 0xFFF0) << 16;
        let limit = u32::from(u16::from_le_bytes([self.cfg[0x22], self.cfg[0x23]]) & 0xFFF0) << 16
            | 0x000F_FFFF;
        (base <= limit).then_some((base, limit))
    }

    /// The prefetchable memory window, likewise.
    pub fn prefetchable_window(&self) -> Option<(u32, u32)> {
        let base = u32::from(u16::from_le_bytes([self.cfg[0x24], self.cfg[0x25]]) & 0xFFF0) << 16;
        let limit = u32::from(u16::from_le_bytes([self.cfg[0x26], self.cfg[0x27]]) & 0xFFF0) << 16
            | 0x000F_FFFF;
        (base <= limit).then_some((base, limit))
    }

    /// The I/O window as (first, last) address in PCI I/O space.
    pub fn io_window(&self) -> Option<(u32, u32)> {
        let upper = |at: usize| u32::from(u16::from_le_bytes([self.cfg[at], self.cfg[at + 1]]));
        let base = upper(0x30) << 16 | u32::from(self.cfg[0x1C] & 0xF0) << 8;
        let limit = upper(0x32) << 16 | u32::from(self.cfg[0x1D] & 0xF0) << 8 | 0xFFF;
        (base <= limit).then_some((base, limit))
    }

    /// Does the bridge pass a memory cycle at `addr` to its secondary bus?
    pub fn passes_memory(&self, addr: u32) -> bool {
        self.memory_enabled()
            && [self.memory_window(), self.prefetchable_window()]
                .into_iter()
                .flatten()
                .any(|(a, b)| (a..=b).contains(&addr))
    }

    /// A hardware reset: the power-on configuration.
    pub fn reset(&mut self) {
        let (vendor, device) = (
            u16::from_le_bytes([self.cfg[0], self.cfg[1]]),
            u16::from_le_bytes([self.cfg[2], self.cfg[3]]),
        );
        *self = PciBridge::new(vendor, device, self.cfg[8]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_is_a_bridges_and_its_fixed_fields_stay() {
        let mut b = PciBridge::dec21154();
        assert_eq!(b.read(0x00), 0x0026_1011);
        assert_eq!(b.read(0x08) >> 8, 0x06_0400, "class: PCI-to-PCI bridge");
        assert_eq!(b.cfg[0x0E], 1, "header type 1");
        for reg in [0x00, 0x08, 0x10, 0x14, 0x28, 0x2C, 0x38] {
            let before = b.read(reg);
            b.write(reg, 0xFFFF_FFFF);
            assert_eq!(b.read(reg), before, "register {reg:02X}");
        }
        // Sizing the base address registers finds none.
        assert_eq!((b.read(0x10), b.read(0x14)), (0, 0));
        b.write(0x0C, 0xFFFF_FFFF);
        assert_eq!(b.read(0x0C), 0x0001_FFFF, "header type kept");
        // No interrupt pin; the line and the control word are kept.
        b.write(0x3C, 0x03A6_FF07);
        assert_eq!(b.read(0x3C), 0x03A6_0007);
    }

    /// What the Blue and White G3's boot block writes, in its order.
    #[test]
    fn the_boot_roms_set_up_opens_bus_1_and_the_mac_io_window() {
        let mut b = PciBridge::dec21154();
        assert!(!b.forwards_bus(0) && !b.forwards_bus(1), "not numbered yet");
        assert_eq!(b.memory_window(), Some((0, 0x000F_FFFF)), "base 0, limit 0");
        assert!(!b.passes_memory(0x0000_1000), "memory decode is off");
        b.write(0x04, 0x0000_0116);
        b.write(0x18, 0x0001_0100);
        b.write(0x20, 0xF3FF_F300);
        b.write(0x24, 0x0000_FFFF);
        b.write(0x30, 0x0000_FFFF);
        assert_eq!((b.primary(), b.secondary(), b.subordinate()), (0, 1, 1));
        assert!(b.forwards_bus(1) && !b.forwards_bus(0) && !b.forwards_bus(2));
        assert_eq!(b.memory_window(), Some((0xF300_0000, 0xF3FF_FFFF)));
        assert_eq!(b.prefetchable_window(), None, "closed: base above limit");
        assert!(b.passes_memory(0xF301_6000) && !b.passes_memory(0xF400_0000));
        assert!(b.memory_enabled() && !b.io_enabled());
        // I/O: base FFFF_xxxx above limit 0000_xxxx, so closed.
        assert_eq!(b.io_window(), None);
        // The chip's own registers keep what they are given.
        b.write(0x40, 0x02FF_0000);
        b.write(0x64, 0x000F_0002);
        assert_eq!((b.read(0x40), b.read(0x64)), (0x02FF_0000, 0x000F_0002));
    }

    #[test]
    fn windows_keep_their_granularity_and_status_bits_clear_when_written() {
        let mut b = PciBridge::dec21154();
        b.write(0x20, 0x8FFF_800F);
        assert_eq!(b.read(0x20), 0x8FF0_8000, "1 MB units");
        assert_eq!(b.memory_window(), Some((0x8000_0000, 0x8FFF_FFFF)));
        b.write(0x1C, 0x0000_2F1F);
        assert_eq!(b.read(0x1C) & 0xFFFF, 0x2111, "4 KB units, 32-bit");
        b.write(0x30, 0);
        assert_eq!(b.io_window(), Some((0x1000, 0x2FFF)));
        b.write(0x04, 0x0000_0001);
        assert!(b.io_enabled());
        // A status error bit, set by the model, clears on a write of one.
        b.cfg[0x07] = 0x20;
        b.write(0x04, 0x2000_0001);
        assert_eq!(b.read(0x04), 0x0000_0001);
        b.reset();
        assert_eq!(b.read(0x18), 0);
        assert_eq!(b.read(0x00), 0x0026_1011);
    }
}
