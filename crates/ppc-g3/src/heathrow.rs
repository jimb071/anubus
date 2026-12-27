//! Heathrow's register decode: the cells' byte registers (ATA, MESH, the
//! SCC, the VIA with Cuda behind it, NVRAM, the floppy controller) and its
//! little-endian word registers (the interrupt controller, the DBDMA
//! channels, BMAC, feature control, the sound cell).

use crate::ata::BusyDrive;
use crate::dma::{clears_run, pulse, SerialLine};
use crate::{
    irq, nvram, screamer, G3Bus, ATA_COMMAND_CYCLES, ROM_BASE, SCC_DMA_BASE, SOUND_BASE,
    SOUND_BOOST_CYCLES,
};

impl G3Bus {
    /// Read a byte of NVRAM. The read of the start-up disk's record puts a
    /// disk chosen from outside there first ([`G3Bus::startup_record`]),
    /// until one is made with the extended PRAM signed: on a blank PRAM the
    /// ROM first sets its defaults, which would wipe a record already there.
    pub(crate) fn read_nvram(&mut self, at: usize) -> u8 {
        if at == nvram::STARTUP_RECORD {
            if let Some(r) = self.startup_record {
                self.nvram[at..at + 4].copy_from_slice(&r);
                if self.nvram[nvram::XPRAM_SIGNATURE] == *b"NuMc" {
                    self.startup_record = None;
                }
            }
        }
        self.nvram[at]
    }

    /// Which SCC register a Heathrow offset is: (channel, 1 = A; data?).
    fn scc_reg(off: u32) -> (usize, bool) {
        if off < 0x13000 {
            (usize::from(off & 2 != 0), off & 4 != 0)
        } else {
            (usize::from(off & 0x20 != 0), off & 0x10 != 0)
        }
    }

    /// Which ATA cell a Heathrow offset belongs to: (cell, offset in it).
    pub(crate) fn ata_cell(off: u32) -> Option<(usize, u32)> {
        match off {
            0x20000..=0x20FFF => Some((0, off - 0x20000)),
            0x21000..=0x21FFF => Some((1, off - 0x21000)),
            _ => None,
        }
    }

    /// Which DBDMA channel a Heathrow offset belongs to.
    fn dma_channel(off: u32) -> Option<(usize, u32)> {
        match off {
            0x8B00..=0x8BFF => Some((0, off - 0x8B00)),
            0x8C00..=0x8CFF => Some((1, off - 0x8C00)),
            _ => None,
        }
    }

    fn log_ata(&mut self, rw: char, off: u32, v: u32) {
        if self.trace_io {
            if self.ata_log.len() >= 4000 {
                self.ata_log.drain(..2000);
            }
            self.ata_log.push((rw, off, v));
        }
    }

    /// Which sound DBDMA channel a Heathrow offset belongs to (0 = output).
    fn sound_channel(off: u32) -> Option<(usize, u32)> {
        match off {
            0x8800..=0x88FF => Some((0, off - 0x8800)),
            0x8900..=0x89FF => Some((1, off - 0x8900)),
            _ => None,
        }
    }

    fn sync_cuda(&mut self) {
        if std::mem::take(&mut self.via.sr_written) {
            self.cuda.sr_written(self.via.sr);
        }
        self.cuda.pb_changed(&mut self.via);
    }

    /// Bring Heathrow's VIA input up to date right after a VIA access.
    /// Heathrow latches rising edges: when a handler clears one interrupt
    /// source and another (a timer) fires a moment later, the line has
    /// been low in between. Sampled only at the periodic device update,
    /// that gap was missed, no edge was latched, and the Mac waited for
    /// ever for an interrupt that was pending (Mac OS 9.2.2 stopped at its
    /// first extension that way).
    fn sample_via_irq(&mut self) {
        let line = self.via.irq();
        self.set_irq(irq::VIA, line);
    }

    fn log_via(&mut self, rw: char, reg: u8, v: u8) {
        if self.via_log.len() >= 400 {
            self.via_log.drain(..200);
        }
        self.via_log.push((rw, reg, v));
    }

    pub(crate) fn heathrow_read8(&mut self, off: u32) -> u8 {
        if let Some((cell, o)) = Self::ata_cell(off) {
            // Registers 16 bytes apart; the data register is two bytes wide.
            let v = self.ata[cell].read((o >> 4) as u8);
            self.ata_step[cell] = true;
            self.pump_ata(cell);
            if o >> 4 != 0 {
                self.log_ata('R', off, u32::from(v));
            }
            return v;
        }
        match off {
            0x10000..=0x10FFF => {
                let v = self.mesh.read((off >> 4) as u8, &mut self.scsi);
                self.pump_mesh();
                v
            }
            // The SCC, at its Mac-compatible addresses (`+0x12000`: B
            // control, A control, B data, A data, two bytes apart; the Mac
            // OS serial driver uses these) and at the `escc` ones.
            0x12000..=0x13FFF => {
                let (ch, data) = Self::scc_reg(off);
                if data {
                    if ch == 1 {
                        self.serial_outstanding = None;
                        self.serial_quiet = 0;
                    }
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                }
            }
            0x16000..=0x17FFF => {
                let reg = ((off - 0x16000) >> 9) as u8 & 15;
                let v = self.via.read(reg);
                if self.trace_io && reg != 13 {
                    self.log_via('R', reg, v);
                }
                self.sample_via_irq();
                v
            }
            0x60000..=0x7FFFF => self.read_nvram((((off - 0x60000) >> 4) & 0x1FFF) as usize),
            0x15000..=0x150FF => {
                let v = self.fdc.read((off >> 4) & 7);
                self.pump_fdc();
                v
            }
            _ => {
                let w = self.heathrow_read32(off & !3);
                (w >> (8 * (off & 3))) as u8
            }
        }
    }

    pub(crate) fn heathrow_write8(&mut self, off: u32, v: u8) {
        if let Some((cell, o)) = Self::ata_cell(off) {
            if o >> 4 != 0 {
                self.log_ata('W', off, u32::from(v));
            }
            self.ata[cell].write((o >> 4) as u8, v);
            if o >> 4 == 7 {
                // The command register: the drive goes to work.
                self.ata_busy[cell] = ATA_COMMAND_CYCLES;
            }
            self.ata_step[cell] = true;
            self.pump_ata(cell);
            return;
        }
        match off {
            0x10000..=0x10FFF => {
                self.mesh.write((off >> 4) as u8, v, &mut self.scsi);
                self.pump_mesh();
            }
            0x12000..=0x13FFF => {
                let (ch, data) = Self::scc_reg(off);
                if data {
                    self.scc.write_data(ch, v);
                    if ch == 1 {
                        self.console.push(v);
                        self.serial_quiet = 0;
                    }
                } else {
                    self.scc.write_ctrl(ch, v);
                    // A channel reset empties the receiver: the byte in
                    // flight is typed again once it is enabled.
                    if !self.scc.rx_enabled(1) {
                        if let Some(b) = self.serial_outstanding.take() {
                            self.serial_in.push_front(b);
                        }
                    }
                }
            }
            0x16000..=0x17FFF => {
                let reg = ((off - 0x16000) >> 9) as u8 & 15;
                if self.trace_io {
                    self.log_via('W', reg, v);
                }
                self.via.write(reg, v);
                self.sync_cuda();
                self.sample_via_irq();
            }
            0x60000..=0x7FFFF => self.nvram[(((off - 0x60000) >> 4) & 0x1FFF) as usize] = v,
            0x15000..=0x150FF => {
                self.fdc.write((off >> 4) & 7, v);
                self.pump_fdc();
            }
            _ => {}
        }
    }

    /// A little-endian 32-bit Heathrow register, as its value.
    pub(crate) fn heathrow_read32(&mut self, off: u32) -> u32 {
        if let Some(v) = self.int_read(off) {
            return v;
        }
        if let Some((ch, o)) = Self::dma_channel(off) {
            let v = self.ata_dma[ch].read(o, &self.ata[ch]);
            self.log_ata('R', off, v);
            return v;
        }
        if (0x8000..0x8100).contains(&off) {
            return self
                .mesh_dma
                .read(off - 0x8000, &self.mesh.dma(&mut self.scsi));
        }
        if let Some((cell, 0x200)) = Self::ata_cell(off) {
            return self.ata[cell].timing;
        }
        if (0x8100..0x8200).contains(&off) {
            return self.fdc_dma.read(off - 0x8100, &self.fdc);
        }
        if (0x8200..0x8400).contains(&off) {
            let ch = ((off - 0x8200) >> 8) as usize;
            return if ch == 0 {
                self.bmac_dma[0].read(off & 0xFF, &self.bmac.tx_dma())
            } else {
                self.bmac_dma[1].read(off & 0xFF, &self.bmac.rx_dma())
            };
        }
        if (0x11000..0x12000).contains(&off) {
            let v = self.bmac_read(off - 0x11000);
            self.pump_bmac();
            return v;
        }
        if let Some((ch, o)) = Self::sound_channel(off) {
            return self.sound_dma[ch].read(o, &screamer::NoStatus);
        }
        if (SCC_DMA_BASE..SCC_DMA_BASE + 0x400).contains(&off) {
            let ch = ((off - SCC_DMA_BASE) >> 8) as usize;
            return self.scc_dma[ch].read(off & 0xFF, &SerialLine);
        }
        match off {
            0x34 => self.fcr[0],
            0x38 => self.fcr[1],
            0x14000..=0x14FFF => self.screamer.read(off - SOUND_BASE),
            _ => 0,
        }
    }

    pub(crate) fn heathrow_write32(&mut self, off: u32, v: u32) {
        self.dma_maybe = true;
        if self.int_write(off, v) {
            return;
        }
        if let Some((ch, o)) = Self::dma_channel(off) {
            self.log_ata('W', off, v);
            if clears_run(o, v) {
                // RUN cleared: the channel's interrupt line goes away.
                self.ata_dma_line[ch] = 0;
            }
            if self.ata_busy[ch] > 0 {
                // The drive is not ready to move data yet: the channel
                // takes the register write and waits.
                let dev = &mut BusyDrive(&mut self.ata[ch]);
                self.ata_dma[ch].write(o, v, &mut self.ram, dev);
            } else {
                let waiting = self.ata[ch].irq();
                self.ata_dma[ch].write(o, v, &mut self.ram, &mut self.ata[ch]);
                self.ata_data_moved(ch, waiting);
            }
            self.pump_ata(ch);
            return;
        }
        if (0x8000..0x8100).contains(&off) {
            let o = off - 0x8000;
            if clears_run(o, v) {
                self.mesh_dma_line = 0;
            }
            self.mesh_dma
                .write(o, v, &mut self.ram, &mut self.mesh.dma(&mut self.scsi));
            self.pump_mesh();
            return;
        }
        if let Some((cell, 0x200)) = Self::ata_cell(off) {
            self.ata[cell].timing = v;
            return;
        }
        if (0x8200..0x8400).contains(&off) {
            let ch = ((off - 0x8200) >> 8) as usize;
            let o = off & 0xFF;
            if clears_run(o, v) {
                self.bmac_dma_line[ch] = 0;
            }
            if ch == 0 {
                self.bmac_dma[0].write(o, v, &mut self.ram, &mut self.bmac.tx_dma());
            } else {
                self.bmac_dma[1].write(o, v, &mut self.ram, &mut self.bmac.rx_dma());
            }
            self.pump_bmac();
            return;
        }
        if (0x11000..0x12000).contains(&off) {
            self.bmac.write(off - 0x11000, v);
            self.pump_bmac();
            return;
        }
        if (0x8100..0x8200).contains(&off) {
            let o = off - 0x8100;
            if clears_run(o, v) {
                self.fdc_dma_line = 0;
            }
            self.fdc_dma.write(o, v, &mut self.ram, &mut self.fdc);
            self.pump_fdc();
            return;
        }
        if let Some((ch, o)) = Self::sound_channel(off) {
            if clears_run(o, v) {
                // RUN cleared: the channel's interrupt line goes away.
                self.sound_dma_line[ch] = 0;
            }
            if ch == 0 {
                let was = self.sound_dma[0].running();
                let rom = Some((ROM_BASE, &self.rom[..]));
                let dev = &mut self.screamer.output();
                self.sound_dma[0].write_rom(o, v, &mut self.ram, rom, dev);
                if !was && self.sound_dma[0].running() {
                    self.sound_boost = SOUND_BOOST_CYCLES;
                }
            } else {
                self.sound_dma[1].write(o, v, &mut self.ram, &mut self.screamer.input());
            }
            self.pump_sound();
            return;
        }
        if (SCC_DMA_BASE..SCC_DMA_BASE + 0x400).contains(&off) {
            let ch = ((off - SCC_DMA_BASE) >> 8) as usize;
            if clears_run(off & 0xFF, v) {
                self.scc_dma_line[ch] = 0;
            }
            self.scc_dma[ch].write(off & 0xFF, v, &mut self.ram, &mut SerialLine);
            let line = pulse(&mut self.scc_dma[ch], &mut self.scc_dma_line[ch]);
            self.set_pulse(irq::SCC_DMA + ch as u32, line);
            return;
        }
        match off {
            0x34 => self.fcr[0] = v,
            0x38 => self.fcr[1] = v,
            0x14000..=0x14FFF => self.screamer.write(off - SOUND_BASE, v),
            _ => {}
        }
    }
}
