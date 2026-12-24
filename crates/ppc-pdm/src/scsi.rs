//! The PDM's SCSI bus: a 53C94 in Curio behind AMIC (registers 16 bytes
//! apart at `+0x10000`, its pseudo-DMA port at `+0x10100`), and AMIC's DMA
//! channel for it: a base address (`+0x32000`, 8-byte aligned), a control
//! and status byte (`+0x32008`) and the address it has reached
//! (`+0x32010`). The chip's interrupt and its DMA request are VIA2's
//! `SCSI_IRQ` and `SCSI_DRQ`. The 8100's second chip (`+0x11000`, its
//! internal bus) has the same pieces: its pseudo-DMA port at `+0x11100`,
//! VIA2's `SCSI2_IRQ` and `SCSI2_DRQ`, and a second channel beside the
//! first (base `+0x32004`, control `+0x32009`, address `+0x32014`). The
//! targets are the disks of an [`mac_devices::Ncr5380`] used only for
//! them. See docs/power-mac-pdm.md, "SCSI".

use mac_devices::ncr53c96::Ncr53c96;

use crate::{via2_int, PdmBus};

/// The chip's registers.
pub const SCSI: u32 = 0x1_0000;
/// The 8100's second chip, for its internal Fast SCSI bus.
pub const SCSI2: u32 = 0x1_1000;
/// The pseudo-DMA port: the chip's DMA byte, through the processor.
pub const PSEUDO_DMA: u32 = 0x100;
/// AMIC's channel: base, control and status, address pointer.
pub const DMA_BASE: u32 = 0x3_2000;
pub const DMA_CTRL: u32 = 0x3_2008;
pub const DMA_ADDR: u32 = 0x3_2010;
/// The 8100's second channel, for the internal bus's chip.
pub const DMA2_BASE: u32 = 0x3_2004;
pub const DMA2_CTRL: u32 = 0x3_2009;
pub const DMA2_ADDR: u32 = 0x3_2014;

/// The channel's control bits: reset (start from the base again), run,
/// interrupt enable, towards the device, the interrupt flag.
pub mod ctrl {
    pub const RESET: u8 = 0x01;
    pub const RUN: u8 = 0x02;
    pub const IE: u8 = 0x08;
    pub const TO_DEVICE: u8 = 0x40;
    pub const FLAG: u8 = 0x80;
}

/// AMIC's SCSI DMA channel.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScsiDma {
    pub base: u32,
    pub addr: u32,
    /// Run, the direction and the interrupt enable as written, and the
    /// interrupt flag.
    pub stat: u8,
    /// Bytes moved since the channel last started (diagnostics).
    pub moved: u64,
}

impl ScsiDma {
    fn write_base(&mut self, off: u32, v: u8) {
        self.base = set_byte(self.base, off, v) & !7;
    }

    fn write_ctrl(&mut self, v: u8) {
        if v & ctrl::RESET != 0 {
            self.stat &= ctrl::IE | ctrl::TO_DEVICE;
            self.addr = self.base;
        }
        if v & ctrl::RUN != 0 {
            self.addr = self.base;
            self.moved = 0;
        }
        self.stat = (self.stat & ctrl::FLAG) | (v & (ctrl::RUN | ctrl::IE | ctrl::TO_DEVICE));
        if v & ctrl::FLAG != 0 {
            self.stat &= !ctrl::FLAG;
        }
    }

    /// Move what `chip` asks for while the channel runs; RAM written is
    /// noted in `wrote` (for the processor's code cache).
    fn run(
        &mut self,
        chip: &mut Ncr53c96,
        targets: &mut mac_devices::Ncr5380,
        ram: &mut RamMap,
        wrote: &mut Vec<(u32, u32)>,
    ) {
        if self.stat & ctrl::RUN == 0 {
            return;
        }
        let start = self.addr;
        while chip.drq() {
            if self.stat & ctrl::TO_DEVICE != 0 {
                let b = ram.get(self.addr).unwrap_or(0xFF);
                chip.dma_write(b, targets);
            } else {
                let b = chip.dma_read();
                ram.set(self.addr, b);
            }
            self.addr = self.addr.wrapping_add(1);
            self.moved += 1;
        }
        if self.stat & ctrl::TO_DEVICE == 0 && self.addr != start {
            wrote.push((start, self.addr.wrapping_sub(start)));
        }
    }
}

/// The SCSI pieces of the board.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Scsi {
    pub chip: Ncr53c96,
    pub dma: ScsiDma,
    /// The 8100's second chip (internal bus); unused on the others.
    pub chip2: Ncr53c96,
    /// The second chip's channel.
    pub dma2: ScsiDma,
}

impl PdmBus {
    /// A byte of the chip or its channel, if `off` (from AMIC's base) is
    /// one of theirs.
    pub(crate) fn scsi_read8(&mut self, off: u32) -> Option<u8> {
        let v = match off {
            SCSI..=0x1_0FFF if off & PSEUDO_DMA != 0 => self.scsi.chip.dma_read(),
            SCSI..=0x1_0FFF => self.scsi.chip.read(((off >> 4) & 15) as u8),
            SCSI2..=0x1_1FFF if self.has_scsi2() && off & PSEUDO_DMA != 0 => {
                self.scsi.chip2.dma_read()
            }
            SCSI2..=0x1_1FFF if self.has_scsi2() => self.scsi.chip2.read(((off >> 4) & 15) as u8),
            DMA_BASE..=0x3_2003 => byte_of(self.scsi.dma.base, off),
            DMA_CTRL => self.scsi.dma.stat,
            DMA_ADDR..=0x3_2013 => byte_of(self.scsi.dma.addr, off),
            DMA2_BASE..=0x3_2007 if self.has_scsi2() => byte_of(self.scsi.dma2.base, off),
            DMA2_CTRL if self.has_scsi2() => self.scsi.dma2.stat,
            DMA2_ADDR..=0x3_2017 if self.has_scsi2() => byte_of(self.scsi.dma2.addr, off),
            _ => return None,
        };
        self.note_scsi(false, off, v);
        self.pump_scsi();
        Some(v)
    }

    pub(crate) fn scsi_write8(&mut self, off: u32, v: u8) -> bool {
        if (SCSI..=0x1_1FFF).contains(&off) || (DMA_BASE..=0x3_2017).contains(&off) {
            self.note_scsi(true, off, v);
        }
        match off {
            SCSI2..=0x1_1FFF if self.has_scsi2() && off & PSEUDO_DMA != 0 => {
                self.scsi.chip2.dma_write(v, &mut self.targets2);
            }
            SCSI2..=0x1_1FFF if self.has_scsi2() => {
                self.scsi
                    .chip2
                    .write(((off >> 4) & 15) as u8, v, &mut self.targets2);
            }
            SCSI..=0x1_0FFF if off & PSEUDO_DMA != 0 => {
                self.scsi.chip.dma_write(v, &mut self.targets);
            }
            SCSI..=0x1_0FFF => {
                self.scsi
                    .chip
                    .write(((off >> 4) & 15) as u8, v, &mut self.targets);
            }
            DMA_BASE..=0x3_2003 => self.scsi.dma.write_base(off, v),
            DMA_CTRL => self.scsi.dma.write_ctrl(v),
            DMA2_BASE..=0x3_2007 if self.has_scsi2() => self.scsi.dma2.write_base(off, v),
            DMA2_CTRL if self.has_scsi2() => self.scsi.dma2.write_ctrl(v),
            _ => return false,
        }
        self.pump_scsi();
        true
    }

    /// Whether the board has the second chip (the 8100).
    pub fn has_scsi2(&self) -> bool {
        self.model == crate::Model::Pm8100
    }

    /// Keep an access in the diagnostic log while it has room.
    fn note_scsi(&mut self, write: bool, off: u32, v: u8) {
        if self.scsi_log.len() < self.scsi_log_max {
            self.scsi_log.push((write, off, v));
        }
    }

    /// Move what the chip asks for while the channel runs, and bring the
    /// chip's interrupt and request to VIA2.
    pub(crate) fn pump_scsi(&mut self) {
        let mut ram = RamMap {
            ram: &mut self.ram,
            sockets: &self.sockets,
            layout: self.model.sockets(),
        };
        let s = &mut self.scsi;
        s.dma.run(
            &mut s.chip,
            &mut self.targets,
            &mut ram,
            &mut self.dma_writes,
        );
        if self.model == crate::Model::Pm8100 {
            s.dma2.run(
                &mut s.chip2,
                &mut self.targets2,
                &mut ram,
                &mut self.dma_writes,
            );
        }
        let mask =
            via2_int::SCSI_IRQ | via2_int::SCSI_DRQ | via2_int::SCSI2_IRQ | via2_int::SCSI2_DRQ;
        let mut flags = self.via2_ifr & !mask;
        if self.scsi.chip.irq() {
            flags |= via2_int::SCSI_IRQ;
        }
        if self.scsi.chip.drq() {
            flags |= via2_int::SCSI_DRQ;
        }
        if self.has_scsi2() {
            if self.scsi.chip2.irq() {
                flags |= via2_int::SCSI2_IRQ;
            }
            if self.scsi.chip2.drq() {
                flags |= via2_int::SCSI2_DRQ;
            }
        }
        if flags != self.via2_ifr {
            self.via2_ifr = flags;
            self.update_via2();
        }
    }
}

/// RAM by physical address, for the channels (the board's RAM and the
/// SIMM sockets, as [`PdmBus::ram_index`] places them).
pub(crate) struct RamMap<'a> {
    pub ram: &'a mut [u8],
    pub sockets: &'a [usize],
    pub layout: crate::SocketLayout,
}

impl RamMap<'_> {
    fn index(&self, pa: u32) -> Option<usize> {
        self.layout
            .ram_index(self.sockets, pa)
            .filter(|&i| i < self.ram.len())
    }

    pub fn get(&self, pa: u32) -> Option<u8> {
        self.index(pa).map(|i| self.ram[i])
    }

    pub fn set(&mut self, pa: u32, v: u8) {
        if let Some(i) = self.index(pa) {
            self.ram[i] = v;
        }
    }
}

fn byte_of(v: u32, off: u32) -> u8 {
    (v >> (8 * (3 - (off & 3)))) as u8
}

fn set_byte(v: u32, off: u32, b: u8) -> u32 {
    let sh = 8 * (3 - (off & 3));
    (v & !(0xFF << sh)) | u32::from(b) << sh
}
