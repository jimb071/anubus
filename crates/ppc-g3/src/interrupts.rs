//! Heathrow's interrupt controller: two banks of 32 inputs, each with an
//! event, an enable and a level register.

use crate::{irq, G3Bus};

impl G3Bus {
    /// Drive an interrupt input: a level source (SCC, VIA) or a pulse.
    pub fn set_irq(&mut self, n: u32, level: bool) {
        let (bank, bit) = ((n / 32) as usize, 1u32 << (n % 32));
        if level {
            // The event register latches rising edges only: Open Firmware's
            // `quit` acknowledges events until the register reads zero.
            if self.int_level[bank] & bit == 0 {
                self.int_event[bank] |= bit;
            }
            self.int_level[bank] |= bit;
        } else {
            self.int_level[bank] &= !bit;
        }
    }

    /// The interrupt controller in one line (diagnostics).
    pub fn irq_debug(&self) -> String {
        format!(
            "bank0 event={:08x} enable={:08x} level={:08x}; bank1 event={:08x} enable={:08x} level={:08x}",
            self.int_event[0],
            self.int_enable[0],
            self.int_level[0],
            self.int_event[1],
            self.int_enable[1],
            self.int_level[1]
        )
    }

    /// True when an enabled interrupt is pending (the CPU's external line).
    pub fn irq_pending(&self) -> bool {
        (0..2).any(|b| self.int_event[b] & self.int_enable[b] != 0)
    }

    pub(crate) fn int_read(&self, off: u32) -> Option<u32> {
        let (bank, reg) = match off {
            0x10..=0x1F => (1, off - 0x10),
            0x20..=0x2F => (0, off - 0x20),
            _ => return None,
        };
        Some(match reg & 0xC {
            0x0 => self.int_event[bank],
            0x4 => self.int_enable[bank],
            0xC => self.int_level[bank],
            _ => 0,
        })
    }

    /// The bits of `v` were written to bank 0's clear register: an ATA
    /// channel's interrupt that is acknowledged there goes down. The Mac
    /// OS's dispatcher works from the level register, so it came back for
    /// a line that stayed up, and the driver's handler had to wait until
    /// the pulse had run out.
    fn ack_ata_dma(&mut self, v: u32) {
        for (cell, n) in [irq::ATA0_DMA, irq::ATA1_DMA].into_iter().enumerate() {
            if v & (1 << n) != 0 {
                self.ata_dma_line[cell] = 0;
                self.set_irq(n, false);
            }
        }
    }

    pub(crate) fn int_write(&mut self, off: u32, v: u32) -> bool {
        let (bank, reg) = match off {
            0x10..=0x1F => (1, off - 0x10),
            0x20..=0x2F => (0, off - 0x20),
            _ => return false,
        };
        if self.trace_io {
            if self.irq_log.len() == 64 {
                self.irq_log.pop_front();
            }
            self.irq_log
                .push_back((off, v, self.int_event[0], self.int_level[0]));
        }
        match reg & 0xC {
            0x4 => self.int_enable[bank] = v,
            // Acknowledge. Bit 31 clears every latched event of the bank
            // at once: the Mac OS nanokernel's interrupt handler writes
            // 0x80000000 and then works from `level & enable`, leaving the
            // devices to the 68k handlers. The one in the Beige's ROM
            // writes it to both clear registers, the one Mac OS 9.2.2
            // brings for the Blue and White to bank 0's alone before it
            // reads both banks, so there it clears bank 1 too (an event of
            // bank 1 whose pulse was over came for ever). Not the other
            // way round: bank 0 has been read by then, and an ATA event
            // since would be lost (the Mac OS 8.5 Installer stopped).
            0x8 if v & 0x8000_0000 != 0 => {
                self.int_event[bank] = 0;
                if bank == 0 {
                    self.int_event[1] = 0;
                }
            }
            0x8 => {
                self.int_event[bank] &= !v;
                if bank == 0 {
                    self.ack_ata_dma(v);
                }
            }
            _ => {}
        }
        true
    }
}
