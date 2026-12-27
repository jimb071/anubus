//! The bus as the processor sees it (`ppc_core::Bus`): RAM, the ROM, the
//! I/O cells, Grackle's registers, the video chip and the slot cards by
//! physical address.

use crate::{
    ati, G3Bus, GRACKLE_ADDR_A, GRACKLE_ADDR_B, GRACKLE_DATA_A, GRACKLE_DATA_B, HEATHROW_BASE,
    PCI_IO_BASE, PCI_IO_SIZE, ROM_BASE, STRAP_BASE,
};
use ppc_core::{Bus, Cpu};

impl G3Bus {
    /// What a read of physical `pa` would return, for RAM, ROM and the ATI
    /// chip's video RAM only, without a read's side effects (no register is
    /// read, nothing is counted or logged): `None` for the devices. A
    /// debugger's view.
    pub fn peek8(&self, pa: u32) -> Option<u8> {
        if let Some(&b) = self.ram.get(pa as usize) {
            return Some(b);
        }
        if pa >= ROM_BASE {
            return self.rom.get((pa - ROM_BASE) as usize).copied();
        }
        match self.ati_target(pa)? {
            ati::Target::Vram(o) => self.ati.as_ref()?.vram.get(o).copied(),
            _ => None,
        }
    }

    /// What a CPU address reaches on the video chip, if anything.
    fn ati_target(&self, pa: u32) -> Option<ati::Target> {
        let a = self.ati.as_ref()?;
        if pa.wrapping_sub(PCI_IO_BASE) < PCI_IO_SIZE {
            a.decode_io(pa - PCI_IO_BASE)
        } else {
            a.decode_mem(pa)
        }
    }

    /// Read a register of the BMAC cell.
    pub(crate) fn bmac_read(&mut self, off: u32) -> u32 {
        // The board says which chip the cell is in.
        if off & 0xFF0 == crate::bmac::reg::CHIPID && self.board == crate::Board::Yosemite {
            return crate::bmac::CHIPID_PADDINGTON;
        }
        self.bmac.read(off)
    }

    /// The offset in the BMAC cell of a bus address inside it.
    fn bmac_offset(pa: u32) -> Option<u32> {
        let off = pa.checked_sub(HEATHROW_BASE + 0x11000)?;
        (off < 0x1000).then_some(off)
    }

    fn note_unmapped(&mut self, pa: u32, write: bool) {
        if self.unmapped.len() < 256 {
            self.unmapped.push((pa, write));
        }
    }
}

impl Bus for G3Bus {
    /// Heathrow's line as it is now: an event the code has just
    /// acknowledged is not taken again on the strength of the line as
    /// [`BeigeG3::run`](crate::BeigeG3::run) last set it.
    fn external_interrupt(&mut self) -> bool {
        self.irq_pending()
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
        let slots = &mut self.slots;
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
        let pa = self.mio(pa);
        if (pa as usize) < self.ram.len() {
            return self.ram[pa as usize];
        }
        if self.trace_io && pa < ROM_BASE {
            *self.io_counts.entry((pa, false)).or_insert(0) += 1;
        }
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, 1)) {
            let v = self.slots.read_in(w, pa, 1);
            self.slot_line(w);
            return v as u8;
        }
        match pa {
            ROM_BASE..=0xFFFF_FFFF => self.rom[(pa - ROM_BASE) as usize],
            HEATHROW_BASE..=0xF307_FFFF => self.heathrow_read8(pa - HEATHROW_BASE),
            GRACKLE_DATA_B..=0xFEFF_FFFF | GRACKLE_DATA_A..=0x8000_0CFF => {
                let v = self.pci_config_read();
                (v >> (8 * (pa & 3))) as u8
            }
            // Board strap register: the halfword at +4 selects the bus clock
            // from a table in the ROM (index 2 = 66.67 MHz).
            STRAP_BASE..=0xFF00_000F => match pa & 7 {
                4 => (self.sysreg >> 8) as u8,
                5 => self.sysreg as u8,
                _ => 0,
            },
            GRACKLE_ADDR_B..=0xFEC0_0003 | GRACKLE_ADDR_A..=0x8000_0CFB => {
                (self.config_addr.swap_bytes() >> (8 * (pa & 3))) as u8
            }
            _ => {
                if let Some(t) = self.ati_target(pa) {
                    if let Some(a) = self.ati.as_mut() {
                        return a.read(t);
                    }
                }
                if let Some(v) = self.slot_read(pa, 1) {
                    return v as u8;
                }
                self.note_unmapped(pa, false);
                0xFF
            }
        }
    }

    fn write8(&mut self, pa: u32, v: u8) {
        let pa = self.mio(pa);
        if (pa as usize) < self.ram.len() {
            self.ram[pa as usize] = v;
            return;
        }
        if self.trace_io && pa < ROM_BASE {
            *self.io_counts.entry((pa, true)).or_insert(0) += 1;
        }
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, 1)) {
            self.slots.write_in(w, pa, u32::from(v), 1, &mut self.ram);
            self.slot_line(w);
            return;
        }
        match pa {
            HEATHROW_BASE..=0xF307_FFFF => self.heathrow_write8(pa - HEATHROW_BASE, v),
            GRACKLE_DATA_B..=0xFEFF_FFFF | GRACKLE_DATA_A..=0x8000_0CFF => {
                self.pci_config_write_byte(pa & 3, v);
            }
            ROM_BASE..=0xFFFF_FFFF => {}
            _ => {
                if let Some(t) = self.ati_target(pa) {
                    if let Some(a) = self.ati.as_mut() {
                        a.write(t, v);
                    }
                    return;
                }
                if self.slot_write(pa, u32::from(v), 1) {
                    return;
                }
                self.note_unmapped(pa, true);
            }
        }
    }

    #[inline]
    fn read16(&mut self, pa: u32) -> u16 {
        let pa = self.mio(pa);
        let i = pa as usize;
        if let Some(b) = self.ram.get(i..i + 2) {
            return u16::from_be_bytes([b[0], b[1]]);
        }
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, 2)) {
            let v = self.slots.read_in(w, pa, 2);
            self.slot_line(w);
            return v as u16;
        }
        if let Some(o) = Self::bmac_offset(pa) {
            // A little-endian 16-bit register half (the drivers use
            // lhbrx): one read, so STATUS clears once.
            let v = self.bmac_read(o);
            self.pump_bmac();
            return ((v >> (8 * (o & 2))) as u16).swap_bytes();
        }
        if !self.slots.is_empty() && pa < ROM_BASE {
            if let Some(v) = self.slot_read(pa, 2) {
                return v as u16;
            }
        }
        u16::from(self.read8(pa)) << 8 | u16::from(self.read8(pa.wrapping_add(1)))
    }

    #[inline]
    fn write16(&mut self, pa: u32, v: u16) {
        let pa = self.mio(pa);
        let i = pa as usize;
        if let Some(b) = self.ram.get_mut(i..i + 2) {
            b.copy_from_slice(&v.to_be_bytes());
            return;
        }
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, 2)) {
            self.slots.write_in(w, pa, u32::from(v), 2, &mut self.ram);
            self.slot_line(w);
            return;
        }
        if let Some(o) = Self::bmac_offset(pa) {
            let v = u32::from(v.swap_bytes());
            let old = self.bmac.peek(o);
            let new = if o & 2 == 0 {
                (old & 0xFFFF_0000) | v
            } else {
                (old & 0xFFFF) | v << 16
            };
            self.bmac.write(o, new);
            self.pump_bmac();
            return;
        }
        if !self.slots.is_empty() && pa < ROM_BASE && self.slot_write(pa, u32::from(v), 2) {
            return;
        }
        self.write8(pa, (v >> 8) as u8);
        self.write8(pa.wrapping_add(1), v as u8);
    }

    #[inline]
    fn fetch32(&mut self, pa: u32) -> u32 {
        let i = pa as usize;
        if let Some(b) = self.ram.get(i..i + 4) {
            return u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        let o = pa.wrapping_sub(ROM_BASE) as usize;
        if let Some(b) = self.rom.get(o..o + 4) {
            return u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        self.read32(pa)
    }

    /// Everything outside RAM and ROM is a device: the ATI driver's
    /// `HOST_DATA` loop `dcbz`s the cacheable aperture line before filling
    /// it, and those zeros must not reach the chip as pixels.
    fn is_device(&self, pa: u32) -> bool {
        (pa as usize) >= self.ram.len() && pa < ROM_BASE
    }

    fn ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }

    fn rom(&self) -> Option<(u32, &[u8])> {
        Some((ROM_BASE, &self.rom))
    }

    #[inline]
    fn read32(&mut self, pa: u32) -> u32 {
        let pa = self.mio(pa);
        let i = pa as usize;
        if i + 4 <= self.ram.len() {
            return u32::from_be_bytes([
                self.ram[i],
                self.ram[i + 1],
                self.ram[i + 2],
                self.ram[i + 3],
            ]);
        }
        if self.trace_io && pa >= self.ram.len() as u32 && pa < ROM_BASE {
            *self.io_counts.entry((pa, false)).or_insert(0) += 1;
        }
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, 4)) {
            let v = self.slots.read_in(w, pa, 4);
            self.slot_line(w);
            return v;
        }
        match pa {
            ROM_BASE..=0xFFFF_FFFC => {
                let o = (pa - ROM_BASE) as usize;
                u32::from_be_bytes([
                    self.rom[o],
                    self.rom[o + 1],
                    self.rom[o + 2],
                    self.rom[o + 3],
                ])
            }
            // Heathrow's word registers are little-endian: the CPU reads
            // them with lwbrx, so hand over the value byte-swapped.
            HEATHROW_BASE..=0xF307_FFFC => {
                let off = pa - HEATHROW_BASE;
                if Self::ata_cell(off).is_some_and(|(_, o)| o < 0x200) {
                    // The data register, four bytes of the stream.
                    return u32::from(self.heathrow_read8(off)) << 24
                        | u32::from(self.heathrow_read8(off)) << 16
                        | u32::from(self.heathrow_read8(off)) << 8
                        | u32::from(self.heathrow_read8(off));
                }
                if (0x13000..0x14000).contains(&off)
                    || (0x16000..0x18000).contains(&off)
                    || (0x60000..0x80000).contains(&off)
                {
                    return u32::from(self.heathrow_read8(off)) << 24;
                }
                self.heathrow_read32(off).swap_bytes()
            }
            GRACKLE_DATA_B..=0xFEFF_FFFC | GRACKLE_DATA_A..=0x8000_0CFC => {
                self.pci_config_read().swap_bytes()
            }
            GRACKLE_ADDR_B | GRACKLE_ADDR_A => self.config_addr,
            _ => {
                // A card's register is read once, as a word.
                if !self.slots.is_empty() {
                    if let Some(v) = self.slot_read(pa, 4) {
                        return v;
                    }
                }
                u32::from(self.read8(pa)) << 24
                    | u32::from(self.read8(pa.wrapping_add(1))) << 16
                    | u32::from(self.read8(pa.wrapping_add(2))) << 8
                    | u32::from(self.read8(pa.wrapping_add(3)))
            }
        }
    }

    fn write32(&mut self, pa: u32, v: u32) {
        let pa = self.mio(pa);
        let i = pa as usize;
        if i + 4 <= self.ram.len() {
            self.ram[i..i + 4].copy_from_slice(&v.to_be_bytes());
            return;
        }
        if self.trace_io && pa >= self.ram.len() as u32 && pa < ROM_BASE {
            *self.io_counts.entry((pa, true)).or_insert(0) += 1;
        }
        if let Some(w) = self.slot_window.filter(|w| w.holds(pa, 4)) {
            self.slots.write_in(w, pa, v, 4, &mut self.ram);
            self.slot_line(w);
            return;
        }
        match pa {
            HEATHROW_BASE..=0xF307_FFFC => {
                let off = pa - HEATHROW_BASE;
                if Self::ata_cell(off).is_some_and(|(_, o)| o < 0x200) {
                    for k in 0..4 {
                        self.heathrow_write8(off, (v >> (24 - 8 * k)) as u8);
                    }
                } else if (0x13000..0x14000).contains(&off)
                    || (0x16000..0x18000).contains(&off)
                    || (0x60000..0x80000).contains(&off)
                {
                    self.heathrow_write8(off, (v >> 24) as u8);
                } else {
                    self.heathrow_write32(off, v.swap_bytes());
                }
            }
            GRACKLE_DATA_B..=0xFEFF_FFFC | GRACKLE_DATA_A..=0x8000_0CFC => {
                self.pci_config_write(v.swap_bytes());
            }
            GRACKLE_ADDR_B | GRACKLE_ADDR_A => self.config_addr = v,
            _ => {
                if !self.slots.is_empty() && self.slot_write(pa, v, 4) {
                    return;
                }
                for k in 0..4 {
                    self.write8(pa.wrapping_add(k), (v >> (24 - 8 * k)) as u8);
                }
            }
        }
    }
}
