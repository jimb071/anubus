//! The MPC106 "Grackle" host bridge's configuration mechanism and what it
//! reaches: the board's PCI functions, the Blue and White G3's 21154 and
//! the cards in the slots, with the slot cards' windows in memory.

use crate::pci::{Card, PciFunction};
use crate::{
    yosemite, Board, G3Bus, ATI_DEV, GRACKLE_ADDR_A, HEATHROW_BASE, HEATHROW_DEV, HEATHROW_SIZE,
    PCI_IO_BASE, SOUND_BASE,
};

impl G3Bus {
    /// The decoded CONFIG_ADDR: (enabled, bus, device, function, register).
    fn config_target(&self) -> (bool, u32, u32, u32, u32) {
        let a = self.config_addr.swap_bytes();
        (
            a & 0x8000_0000 != 0,
            (a >> 16) & 0xFF,
            (a >> 11) & 0x1F,
            (a >> 8) & 7,
            a & 0xFC,
        )
    }

    /// Function `func` of device `dev`: function 0 of the board's own
    /// devices, any function of a card in a slot.
    fn pci_function(&mut self, bus: u32, dev: u32, func: u32) -> Option<&mut PciFunction> {
        if self.board == Board::Yosemite {
            return self.yosemite_function(bus, dev, func);
        }
        if bus != 0 {
            return None;
        }
        if func != 0 {
            return self.slots.function_of(dev as u8, func as u8);
        }
        match dev {
            0 => Some(&mut self.host),
            HEATHROW_DEV => Some(&mut self.heathrow_cfg),
            ATI_DEV => self.ati.as_mut().map(|a| &mut a.cfg),
            _ if self.slots.card(dev as u8).is_some() => self.slots.function(dev as u8),
            _ => self
                .probe_funcs
                .iter_mut()
                .find(|(d, _)| *d == dev)
                .map(|(_, f)| f),
        }
    }

    /// A function of the Blue and White G3. Bus 0 has the host bridge and
    /// the 66 MHz slot's card; the bus the 21154 numbers as its secondary
    /// has Paddington and the cards of the other slots. (The 21154 itself
    /// is not a `PciFunction`: see `bridge_target`.)
    fn yosemite_function(&mut self, bus: u32, dev: u32, func: u32) -> Option<&mut PciFunction> {
        let behind = self
            .bridge
            .as_ref()
            .is_some_and(|b| bus != 0 && b.secondary() == bus as u8);
        if bus != 0 && !behind {
            return None;
        }
        match (behind, dev, func) {
            (false, 0, 0) => Some(&mut self.host),
            (true, yosemite::MAC_IO_DEV, 0) => Some(&mut self.heathrow_cfg),
            (false, yosemite::SLOT_66_DEV, _) | (true, 0..=6, _)
                if self.slots.card(dev as u8).is_some() =>
            {
                self.slots.function_of(dev as u8, func as u8)
            }
            _ => self
                .probe_funcs
                .iter_mut()
                .find(|(d, _)| *d == (bus << 8 | dev) && func == 0)
                .map(|(_, f)| f),
        }
    }

    /// The slot card (or board device kept as one) whose function 0 a
    /// configuration cycle addresses.
    fn config_card(&mut self, bus: u32, dev: u32, func: u32) -> Option<&mut Card> {
        if func != 0 {
            return None;
        }
        let ours = match self.board {
            Board::Gossamer => bus == 0,
            Board::Yosemite => {
                if bus == 0 {
                    dev == yosemite::SLOT_66_DEV
                } else {
                    dev <= 6
                        && self
                            .bridge
                            .as_ref()
                            .is_some_and(|b| b.secondary() == bus as u8)
                }
            }
        };
        if ours {
            self.slots.card(dev as u8)
        } else {
            None
        }
    }

    /// The address the built-in devices decode for `pa`: an address in
    /// the I/O cells' window, wherever that is, is the same offset from
    /// [`HEATHROW_BASE`].
    #[inline]
    pub(crate) fn mio(&self, pa: u32) -> u32 {
        if self.mio_base != HEATHROW_BASE && pa.wrapping_sub(self.mio_base) < HEATHROW_SIZE {
            HEATHROW_BASE + (pa - self.mio_base)
        } else {
            pa
        }
    }

    /// After a configuration write: the Blue and White G3's I/O cells
    /// move to where Paddington's base address register says, once its
    /// memory space is enabled.
    fn place_mac_io(&mut self) {
        if self.board != Board::Yosemite {
            return;
        }
        let base = self.heathrow_cfg.read(0x10) & !(HEATHROW_SIZE - 1);
        if self.heathrow_cfg.read(0x04) & 2 != 0 && base != 0 && base != self.mio_base {
            self.mio_base = base;
            self.screamer.quad_base = Some(base + SOUND_BASE);
        }
    }

    /// The configuration cycle is for the 21154 itself.
    fn bridge_target(&self, bus: u32, dev: u32, func: u32) -> bool {
        self.bridge.is_some() && bus == 0 && dev == yosemite::BRIDGE_DEV && func == 0
    }

    pub(crate) fn pci_config_read(&mut self) -> u32 {
        let (en, bus, dev, func, reg) = self.config_target();
        if !en {
            return 0xFFFF_FFFF;
        }
        let v = if self.bridge_target(bus, dev, func) {
            self.bridge.as_ref().map_or(0xFFFF_FFFF, |b| b.read(reg))
        } else {
            if let Some(c) = self.config_card(bus, dev, func) {
                c.card_mut().config_sync();
            }
            match self.pci_function(bus, dev, func) {
                Some(f) => f.read(reg),
                None => 0xFFFF_FFFF,
            }
        };
        if self.trace_io && self.pci_log.len() < 4096 {
            self.pci_log.push((bus << 8 | dev, reg, false, v));
        }
        v
    }

    /// A byte write into the configuration data window: byte `lane` of the
    /// selected register.
    pub(crate) fn pci_config_write_byte(&mut self, lane: u32, v: u8) {
        let (en, bus, dev, func, reg) = self.config_target();
        if !en {
            return;
        }
        if self.trace_io && self.pci_log.len() < 4096 {
            self.pci_log
                .push((bus << 8 | dev, reg + lane, true, u32::from(v)));
        }
        let sh = 8 * lane;
        if self.bridge_target(bus, dev, func) {
            if let Some(b) = self.bridge.as_mut() {
                let cur = b.read(reg);
                b.write(reg, (cur & !(0xFF << sh)) | (u32::from(v) << sh));
            }
            return;
        }
        let Some(f) = self.pci_function(bus, dev, func) else {
            return;
        };
        let cur = f.read(reg);
        f.write(reg, (cur & !(0xFF << sh)) | (u32::from(v) << sh));
        if let Some(c) = self.config_card(bus, dev, func) {
            c.card_mut().config_written((reg + lane) as u8, v);
        }
        self.slot_window = None;
        self.place_mac_io();
    }

    pub(crate) fn pci_config_write(&mut self, v: u32) {
        let (en, bus, dev, func, reg) = self.config_target();
        if !en {
            return;
        }
        if self.trace_io && self.pci_log.len() < 4096 {
            self.pci_log.push((bus << 8 | dev, reg, true, v));
        }
        if bus == 0 && dev == 0 && self.grackle_log.len() < 400 {
            self.grackle_log.push((reg, v));
        }
        if self.bridge_target(bus, dev, func) {
            if let Some(b) = self.bridge.as_mut() {
                b.write(reg, v);
            }
        } else if let Some(f) = self.pci_function(bus, dev, func) {
            f.write(reg, v);
            if let Some(c) = self.config_card(bus, dev, func) {
                for (k, b) in v.to_le_bytes().into_iter().enumerate() {
                    c.card_mut().config_written((reg as usize + k) as u8, b);
                }
            }
        }
        self.slot_window = None;
        self.place_mac_io();
    }

    /// A load of `size` bytes from a slot card's window, if `pa` is in one.
    pub(crate) fn slot_read(&mut self, pa: u32, size: u8) -> Option<u32> {
        let w = self.slots.window(pa)?;
        self.keep_slot_window(w, pa, size);
        let v = self.slots.read_in(w, pa, size);
        self.slot_line(w);
        Some(v)
    }

    /// The interrupt line of the card `w` belongs to, into Heathrow after
    /// an access to the card: a card that drops its line and raises it
    /// again between two device updates (the next phase of a SCSI
    /// command, started by the handler's own store) makes a new edge, as
    /// it does on the wire.
    #[inline]
    pub(crate) fn slot_line(&mut self, w: mac_devices::pci::Window) {
        let p = &self.slots.cards[w.card()];
        let (n, line) = (p.irq, p.card.card().irq());
        self.set_irq(n, line);
    }

    /// A store of `size` bytes to a slot card's window; false when `pa` is
    /// in none.
    pub(crate) fn slot_write(&mut self, pa: u32, v: u32, size: u8) -> bool {
        let Some(w) = self.slots.window(pa) else {
            return false;
        };
        self.keep_slot_window(w, pa, size);
        self.slots.write_in(w, pa, v, size, &mut self.ram);
        self.slot_line(w);
        true
    }

    /// Remember `w` for the next access when it is safe to try it before
    /// the built-in devices: it lies in PCI memory space below the I/O
    /// space (so clear of Grackle's map B registers, the strap register
    /// and the ROM) and shares no address with Heathrow, Grackle's map A
    /// registers or the video chip's windows.
    fn keep_slot_window(&mut self, w: mac_devices::pci::Window, pa: u32, size: u8) {
        let clear = w.holds(pa, size)
            && !w.overlaps(PCI_IO_BASE, 0u32.wrapping_sub(PCI_IO_BASE))
            && !w.overlaps(HEATHROW_BASE, HEATHROW_SIZE)
            && !w.overlaps(GRACKLE_ADDR_A, 8)
            && !w.overlaps(0, self.ram.len() as u32)
            && self
                .ati
                .as_ref()
                .is_none_or(|a| a.mem_windows().all(|(b, s)| !w.overlaps(b, s)));
        if clear {
            self.slot_window = Some(w);
        }
    }
}
