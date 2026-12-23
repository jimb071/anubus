//! The CMD PCI0646U2 Ultra ATA controller of the Blue and White G3
//! (`pci-ata@1` behind the 21154): two ATA channels in PCI native mode and
//! a bus-master DMA engine for each.
//!
//! **Configuration space**: `1095:0646`, class `0x01018F` (IDE, both
//! channels native), revision 7, INTA#. Five I/O base address registers:
//! the primary channel's command block (8 bytes: the task file, the data
//! register two bytes wide) and control block (4 bytes: device control
//! and alternate status at `+2`), the secondary channel's two, and the
//! bus-master block (16 bytes). The chip's own registers:
//!
//! | Offset | Register | Modelled |
//! |---|---|---|
//! | `0x50` | CFR | bit 2: the primary channel's interrupt is pending (a 1 written clears it) |
//! | `0x51` | CNTRL | kept (bits 2 and 3 enable the channels) |
//! | `0x52`-`0x5B` | timing | kept; `0x57` (ARTTIM23) bit 4: the secondary channel's interrupt is pending (a 1 clears it) |
//! | `0x70`-`0x7F` | the bus-master block again | as the I/O block below |
//!
//! **The bus-master block** (channel `c` at `8c`):
//!
//! | Offset | Register | |
//! |---|---|---|
//! | `+0` | command | bit 0 start, bit 3 the direction (set: drive to memory) |
//! | `+1` | MRDMODE (primary's block only) | bits 2 and 3: a channel's interrupt is pending (a 1 clears it); bits 4 and 5 block the channel's interrupt |
//! | `+2` | status | bit 0 active, bit 1 error, bit 2 the drive interrupted (a 1 clears 1 and 2), bits 5 and 6 kept |
//! | `+3` | UDIDETCR | kept (the Ultra DMA mode) |
//! | `+4` | the descriptor table's address | |
//!
//! A descriptor is eight bytes, little-endian: a memory address, a byte
//! count in 16 bits (0 = 64 KB) and bit 31 of the second word on the
//! table's last entry. Memory addresses are RAM addresses (the host
//! bridge maps PCI memory space from 0 onto RAM).
//!
//! **Timing.** As the board's own ATA cells do: a drive takes
//! [`ATA_COMMAND_CYCLES`] over a command before its data moves or its
//! interrupt shows, and [`ATA_STEP_CYCLES`] before an interrupt that
//! answers the host's access (the next block of a PIO transfer).
//!
//! **The interrupt line** is the two drives' lines, each unless blocked
//! in MRDMODE; the pending bits latch a line's rise until software clears
//! them, and read as set while the line is up.
//!
//! Not modelled: the timing registers' effect, the read-ahead mode, the
//! Ultra DMA CRC error path.

use crate::ata::{AtaChannel, Drive, ATA_COMMAND_CYCLES, ATA_STEP_CYCLES};
use crate::dbdma::DmaDevice;
use crate::pci::{PciCard, PciFunction};

pub const VENDOR: u16 = 0x1095;
pub const DEVICE: u16 = 0x0646;

/// Configuration offsets of the chip's own registers.
pub mod reg {
    pub const CFR: u8 = 0x50;
    pub const CNTRL: u8 = 0x51;
    pub const ARTTIM23: u8 = 0x57;
    /// The bus-master block's copy in configuration space.
    pub const BUS_MASTER: u8 = 0x70;
    pub const MRDMODE: u8 = 0x71;
}

/// One channel's bus-master engine and interrupt state.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Engine {
    command: u8,
    status: u8,
    udma: u8,
    /// The descriptor in use and the bytes of it already moved.
    table: u32,
    moved: usize,
    /// The table's last descriptor is done.
    ended: bool,
    /// Device cycles until the drive's data and interrupt show.
    busy: u32,
    /// The host touched the channel since the line was last looked at.
    step: bool,
    /// The drive's interrupt as the chip shows it, and its latch.
    line: bool,
    pending: bool,
}

/// The controller with its two channels.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Cmd646 {
    pub cfg: PciFunction,
    pub channels: [AtaChannel; 2],
    engines: [Engine; 2],
    mrdmode: u8,
    /// Guest RAM written by DMA since the last `take_writes`.
    #[serde(skip)]
    writes: Vec<(u32, u32)>,
    /// Bytes moved by DMA, and transfers started (diagnostics).
    #[serde(skip)]
    pub dma_bytes: u64,
    #[serde(skip)]
    pub dma_starts: u64,
    /// Task-file accesses (diagnostics).
    #[serde(skip)]
    pub accesses: u64,
}

impl Default for Cmd646 {
    fn default() -> Cmd646 {
        Cmd646::new()
    }
}

impl Cmd646 {
    pub fn new() -> Cmd646 {
        let mut c = Cmd646 {
            cfg: Cmd646::fresh_config(),
            channels: [AtaChannel::new(), AtaChannel::new()],
            engines: Default::default(),
            mrdmode: 0,
            writes: Vec::new(),
            dma_bytes: 0,
            dma_starts: 0,
            accesses: 0,
        };
        c.config_sync();
        c
    }

    fn fresh_config() -> PciFunction {
        let mut cfg = PciFunction::new(VENDOR, DEVICE, 0x01_018F, 7);
        for (n, size) in [8, 4, 8, 4, 16].into_iter().enumerate() {
            cfg.set_bar(n, size, 1);
        }
        cfg.set_interrupt_pin(1);
        // Both channels enabled.
        cfg.cfg[usize::from(reg::CNTRL)] = 0x0C;
        cfg
    }

    /// Attach `drive` as `unit` (0 = master) of `channel`.
    pub fn attach(&mut self, channel: usize, unit: usize, drive: Drive) {
        self.channels[channel & 1].attach(unit, drive);
    }

    /// A read of the bus-master block's byte `o` (0-15).
    fn bm_read(&self, o: usize) -> u8 {
        let e = &self.engines[(o >> 3) & 1];
        match o & 15 {
            1 => self.mrdmode_now(),
            o => match o & 7 {
                0 => e.command,
                2 => e.status,
                3 => e.udma,
                r @ 4..=7 => (e.table >> (8 * (r - 4))) as u8,
                _ => 0,
            },
        }
    }

    /// MRDMODE with the pending bits as they stand.
    fn mrdmode_now(&self) -> u8 {
        let mut v = self.mrdmode & 0x33;
        for (c, e) in self.engines.iter().enumerate() {
            if e.pending || e.line {
                v |= 4 << c;
            }
        }
        v
    }

    /// A write of the bus-master block's byte `o`.
    fn bm_write(&mut self, o: usize, v: u8) {
        let c = (o >> 3) & 1;
        if o & 15 == 1 {
            self.mrdmode = v & 0x33;
            for (c, e) in self.engines.iter_mut().enumerate() {
                if v & (4 << c) != 0 {
                    e.pending = false;
                }
            }
            return;
        }
        let e = &mut self.engines[c];
        match o & 7 {
            0 => {
                let was = e.command;
                e.command = v & 0x09;
                if v & 1 != 0 && was & 1 == 0 {
                    e.moved = 0;
                    e.ended = false;
                    e.status |= 1;
                    self.channels[c].dma_start();
                    self.dma_starts += 1;
                } else if v & 1 == 0 {
                    e.status &= !1;
                }
            }
            2 => {
                e.status = (e.status & !0x60) | (v & 0x60);
                e.status &= !(v & 0x06);
            }
            3 => e.udma = v,
            r @ 4..=7 => {
                let sh = 8 * (r - 4);
                e.table = (e.table & !(0xFF << sh)) | u32::from(v) << sh;
                if r == 4 {
                    e.table &= !3;
                }
            }
            _ => {}
        }
    }

    /// Move what channel `c`'s drive has or wants through the descriptor
    /// table, and bring its interrupt up to date.
    fn pump(&mut self, c: usize, ram: &mut [u8]) {
        let e = &mut self.engines[c];
        let ch = &mut self.channels[c];
        if e.busy > 0 {
            // The drive is still at it; an interrupt the host took back
            // by reading the status goes down at once.
            if !ch.irq() {
                e.line = false;
            }
            e.step = false;
            return;
        }
        if e.command & 1 != 0 && !e.ended {
            let to_memory = e.command & 8 != 0;
            loop {
                let t = e.table as usize;
                let Some(d) = ram.get(t..t + 8) else {
                    e.status |= 2;
                    e.ended = true;
                    break;
                };
                let addr = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
                let count = match u16::from_le_bytes([d[4], d[5]]) {
                    0 => 0x1_0000,
                    n => usize::from(n),
                };
                let last = d[7] & 0x80 != 0;
                let (from, to) = (addr + e.moved, addr + count);
                if to > ram.len() {
                    e.status |= 2;
                    e.ended = true;
                    break;
                }
                let n = if to_memory {
                    let n = ch.dma_read(&mut ram[from..to]);
                    if n > 0 {
                        self.writes.push((from as u32, (from + n) as u32));
                    }
                    n
                } else {
                    ch.dma_write(&ram[from..to])
                };
                e.moved += n;
                self.dma_bytes += n as u64;
                if from + n < to {
                    // The drive has no more, or is not ready.
                    break;
                }
                e.moved = 0;
                if last {
                    e.ended = true;
                    break;
                }
                e.table = e.table.wrapping_add(8);
            }
            if ch.dma_done() {
                e.status &= !1;
            }
        }
        let level = ch.irq();
        if level && !e.line && e.step {
            // A new assertion in answer to the host's access: a moment
            // later.
            e.step = false;
            e.busy = ATA_STEP_CYCLES;
            return;
        }
        e.step = false;
        if level && !e.line {
            e.pending = true;
            e.status |= 4;
        }
        e.line = level;
    }

    /// Which channel and register an access to window `bar` at `off` is:
    /// (channel, the [`AtaChannel`] register).
    fn task_file(bar: usize, off: u32) -> Option<(usize, u8)> {
        match (bar, off) {
            (0 | 2, 0..=7) => Some((bar / 2, off as u8)),
            (1 | 3, 2) => Some((bar / 2, 0x16)),
            _ => None,
        }
    }

    fn io_read(&mut self, bar: usize, off: u32) -> u8 {
        if bar == 4 {
            return self.bm_read(off as usize & 15);
        }
        let Some((c, r)) = Cmd646::task_file(bar, off) else {
            return 0;
        };
        self.accesses += 1;
        let v = self.channels[c].read(r);
        self.engines[c].step = true;
        if !self.channels[c].irq() {
            // The status read took the drive's interrupt back.
            self.engines[c].line = false;
        }
        v
    }

    fn io_write(&mut self, bar: usize, off: u32, v: u8, ram: &mut [u8]) {
        if bar == 4 {
            self.bm_write(off as usize & 15, v);
            self.pump(off as usize >> 3 & 1, ram);
            return;
        }
        let Some((c, r)) = Cmd646::task_file(bar, off) else {
            return;
        };
        self.accesses += 1;
        self.channels[c].write(r, v);
        if r == 7 {
            self.engines[c].busy = ATA_COMMAND_CYCLES;
        }
        self.engines[c].step = true;
        self.pump(c, ram);
    }
}

impl PciCard for Cmd646 {
    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    fn config_mut(&mut self) -> &mut PciFunction {
        &mut self.cfg
    }

    fn config_sync(&mut self) {
        let pending = |e: &Engine| e.pending || e.line;
        let (p, s) = (pending(&self.engines[0]), pending(&self.engines[1]));
        let set = |cfg: &mut PciFunction, r: u8, bit: u8, on: bool| {
            let b = &mut cfg.cfg[usize::from(r)];
            *b = (*b & !bit) | if on { bit } else { 0 };
        };
        set(&mut self.cfg, reg::CFR, 4, p);
        set(&mut self.cfg, reg::ARTTIM23, 0x10, s);
        for o in 0..16 {
            self.cfg.cfg[usize::from(reg::BUS_MASTER) + o] = self.bm_read(o);
        }
    }

    fn config_written(&mut self, off: u8, v: u8) {
        match off {
            reg::CFR if v & 4 != 0 => self.engines[0].pending = false,
            reg::ARTTIM23 if v & 0x10 != 0 => self.engines[1].pending = false,
            o if (reg::BUS_MASTER..reg::BUS_MASTER + 16).contains(&o) => {
                self.bm_write(usize::from(o - reg::BUS_MASTER), v);
            }
            _ => {}
        }
        self.config_sync();
    }

    fn read(&mut self, bar: usize, off: u32) -> u32 {
        if matches!(bar, 0 | 2) && off == 0 {
            // The data register read 32 bits wide: four bytes of data.
            return u32::from_le_bytes([0; 4].map(|_| self.io_read(bar, 0)));
        }
        u32::from_le_bytes([0, 1, 2, 3].map(|k| self.io_read(bar, off + k)))
    }

    fn read_wide(&mut self, bar: usize, off: u32, size: u8) -> Option<u32> {
        // The data register is two bytes wide: a 16-bit load at its
        // address is two bytes of data, not the data and error registers.
        (matches!(bar, 0 | 2) && off == 0 && size == 2).then(|| {
            let a = self.io_read(bar, 0);
            u32::from(a) << 8 | u32::from(self.io_read(bar, 0))
        })
    }

    fn read_byte(&mut self, bar: usize, off: u32) -> u8 {
        self.io_read(bar, off)
    }

    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, ram: &mut [u8]) {
        if matches!(bar, 0 | 2) && off == 0 && mask & 0xFFFF == 0xFFFF {
            // A store 16 or 32 bits wide at the data register: all data.
            for k in 0..4 {
                if mask >> (8 * k) & 0xFF != 0 {
                    self.io_write(bar, 0, (le >> (8 * k)) as u8, ram);
                }
            }
            return;
        }
        for k in 0..4 {
            if mask >> (8 * k) & 0xFF != 0 {
                self.io_write(bar, off + k, (le >> (8 * k)) as u8, ram);
            }
        }
    }

    fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        for c in 0..2 {
            let e = &mut self.engines[c];
            if e.busy > 0 {
                e.busy = e.busy.saturating_sub(cycles);
                if e.busy > 0 {
                    continue;
                }
            }
            self.pump(c, ram);
        }
    }

    fn irq(&self) -> bool {
        self.engines
            .iter()
            .enumerate()
            .any(|(c, e)| e.line && self.mrdmode & (0x10 << c) == 0)
    }

    fn reset(&mut self) {
        self.cfg = Cmd646::fresh_config();
        self.engines = Default::default();
        self.mrdmode = 0;
        for ch in &mut self.channels {
            ch.reset();
        }
        self.config_sync();
    }

    fn take_writes(&mut self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.writes)
    }

    fn io_space(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTOR: usize = 512;

    /// A controller with a 64-sector disk as the primary master, sector
    /// `n` filled with byte `n`.
    fn controller() -> Cmd646 {
        let mut image = vec![0u8; 64 * SECTOR];
        for (n, s) in image.chunks_mut(SECTOR).enumerate() {
            s.fill(n as u8);
        }
        let mut c = Cmd646::new();
        c.attach(0, 0, Drive::disk(image));
        c
    }

    fn settle(c: &mut Cmd646, ram: &mut [u8]) {
        for _ in 0..64 {
            c.advance(ATA_COMMAND_CYCLES, ram);
        }
    }

    fn task(c: &mut Cmd646, ram: &mut [u8], lba: u8, count: u8, command: u8) {
        for (r, v) in [
            (6, 0xE0),
            (2, count),
            (3, lba),
            (4, 0),
            (5, 0),
            (7, command),
        ] {
            c.io_write(0, r, v, ram);
        }
    }

    /// The identity software sizes and places: five I/O windows, both
    /// channels native, INTA#.
    #[test]
    fn the_configuration_space_is_a_native_mode_ide_controller() {
        let mut c = Cmd646::new();
        assert_eq!(c.cfg.read(0), 0x0646_1095);
        assert_eq!(c.cfg.read(8), 0x0101_8F07);
        assert_eq!(c.cfg.read(0x3C) >> 8 & 0xFF, 1);
        for (n, size) in [8u32, 4, 8, 4, 16].into_iter().enumerate() {
            let r = 0x10 + 4 * n as u32;
            c.cfg.write(r, 0xFFFF_FFFF);
            assert_eq!(c.cfg.read(r), !(size - 1) | 1, "register {n}");
            c.cfg.write(r, 0x1000 + 0x100 * n as u32);
            assert_eq!(c.cfg.io_window(n), Some((0x1000 + 0x100 * n as u32, size)));
        }
        assert!(c.io_space());
    }

    /// READ SECTORS through the task file: the interrupt comes after the
    /// drive's time, latches in CFR and MRDMODE, and goes when the status
    /// is read; the pending bits stay until a 1 is written.
    #[test]
    fn a_pio_read_interrupts_and_latches_its_pending_bits() {
        let mut c = controller();
        let mut ram = vec![0u8; 0x1000];
        task(&mut c, &mut ram, 5, 1, 0x20);
        assert!(!c.irq(), "the drive takes time over the command");
        settle(&mut c, &mut ram);
        assert!(c.irq());
        c.config_sync();
        assert_eq!(c.cfg.cfg[usize::from(reg::CFR)] & 4, 4);
        assert_eq!(c.bm_read(1) & 0x0C, 4);
        // The alternate status leaves the interrupt; the status takes it.
        assert_eq!(c.io_read(1, 2) & 0x08, 0x08, "DRQ");
        assert!(c.irq());
        assert_eq!(c.io_read(0, 7) & 0x08, 0x08);
        assert!(!c.irq());
        // The data register 16 bits wide, then a byte at a time.
        assert_eq!(c.read_wide(0, 0, 2), Some(0x0505));
        assert_eq!(c.read_wide(0, 1, 2), None);
        assert_eq!(c.read_wide(1, 0, 2), None);
        let data: Vec<u8> = (2..SECTOR).map(|_| c.io_read(0, 0)).collect();
        assert!(data.iter().all(|&b| b == 5));
        assert_eq!(c.io_read(1, 2) & 0x08, 0, "the block is read");
        // Still pending until cleared, through either register.
        assert_eq!(c.bm_read(1) & 4, 4);
        c.config_written(reg::CFR, 4);
        assert_eq!(c.bm_read(1) & 4, 0);
        assert_eq!(c.cfg.cfg[usize::from(reg::CFR)] & 4, 0);
        // Blocked in MRDMODE, the line stays down.
        task(&mut c, &mut ram, 6, 1, 0x20);
        c.bm_write(1, 0x10);
        settle(&mut c, &mut ram);
        assert!(!c.irq());
        assert_eq!(c.bm_read(1) & 4, 4, "pending all the same");
        c.bm_write(1, 0);
        assert!(c.irq());
    }

    /// READ DMA through a table of two descriptors, the second marked
    /// last: the sectors arrive in memory, the engine goes inactive and
    /// its status shows the drive's interrupt.
    #[test]
    fn a_dma_read_follows_the_descriptor_table() {
        let mut c = controller();
        let mut ram = vec![0u8; 0x8000];
        // The table at 0x100: 512 bytes to 0x2000, 1024 to 0x4000.
        let table = [(0x2000u32, 512u32), (0x4000, 1024 | 0x8000_0000)];
        for (k, (addr, count)) in table.into_iter().enumerate() {
            ram[0x100 + 8 * k..][..4].copy_from_slice(&addr.to_le_bytes());
            ram[0x104 + 8 * k..][..4].copy_from_slice(&count.to_le_bytes());
        }
        for (k, b) in 0x100u32.to_le_bytes().into_iter().enumerate() {
            c.io_write(4, 4 + k as u32, b, &mut ram);
        }
        task(&mut c, &mut ram, 9, 3, 0xC8);
        c.io_write(4, 0, 0x09, &mut ram);
        assert_eq!(c.bm_read(2) & 1, 1, "active");
        assert!(ram[0x2000..0x2200].iter().all(|&b| b == 0), "not yet");
        settle(&mut c, &mut ram);
        assert!(ram[0x2000..0x2200].iter().all(|&b| b == 9));
        assert!(ram[0x4000..0x4200].iter().all(|&b| b == 10));
        assert!(ram[0x4200..0x4400].iter().all(|&b| b == 11));
        assert_eq!(ram[0x4400], 0);
        assert_eq!(c.bm_read(2) & 5, 4, "inactive, interrupted");
        assert!(c.irq());
        assert_eq!(c.take_writes().len(), 2);
        // The status bit clears with a 1; the drive's with its status.
        c.io_write(4, 2, 4, &mut ram);
        assert_eq!(c.bm_read(2) & 4, 0);
        c.io_write(4, 0, 0, &mut ram);
        c.io_read(0, 7);
        c.advance(1, &mut ram);
        assert!(!c.irq());
    }

    /// WRITE DMA from memory, read back with READ DMA; the bus-master
    /// block answers in configuration space too.
    #[test]
    fn a_dma_write_reaches_the_disk() {
        let mut c = controller();
        let mut ram = vec![0u8; 0x8000];
        ram[0x2000..0x2400].fill(0xA5);
        ram[0x100..0x104].copy_from_slice(&0x2000u32.to_le_bytes());
        ram[0x104..0x108].copy_from_slice(&(1024u32 | 0x8000_0000).to_le_bytes());
        // The table's address through configuration space.
        for (k, b) in 0x100u32.to_le_bytes().into_iter().enumerate() {
            c.config_written(reg::BUS_MASTER + 4 + k as u8, b);
        }
        assert_eq!(c.cfg.read(0x74), 0x100);
        task(&mut c, &mut ram, 20, 2, 0xCA);
        c.io_write(4, 0, 0x01, &mut ram);
        settle(&mut c, &mut ram);
        assert_eq!(c.bm_read(2) & 1, 0);
        c.io_read(0, 7);
        c.io_write(4, 0, 0, &mut ram);
        ram[0x2000..0x2400].fill(0);
        task(&mut c, &mut ram, 20, 2, 0xC8);
        c.io_write(4, 0, 0x09, &mut ram);
        settle(&mut c, &mut ram);
        assert!(ram[0x2000..0x2400].iter().all(|&b| b == 0xA5));
        // A table outside memory is an error, not a panic.
        c.io_write(4, 0, 0, &mut ram);
        c.io_read(0, 7);
        for k in 0..4 {
            c.io_write(4, 4 + k, 0xF0, &mut ram);
        }
        task(&mut c, &mut ram, 20, 1, 0xC8);
        c.io_write(4, 0, 0x09, &mut ram);
        settle(&mut c, &mut ram);
        assert_eq!(c.bm_read(2) & 2, 2);
    }
}
