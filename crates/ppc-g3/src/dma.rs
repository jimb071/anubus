//! The DBDMA channels of Heathrow's cells (ATA, MESH, the floppy
//! controller, BMAC, sound, the serial ports): what a channel sees of a
//! device that is not ready or not there, the channels' interrupt pulses,
//! and the pumps that run a cell's channels and bring its interrupt inputs
//! up to date.

use crate::{ata, dbdma, irq, G3Bus, ATA_STEP_CYCLES, ROM_BASE};

/// How long a DBDMA channel's interrupt pulse lasts, in device cycles
/// (7.8 MHz): about 130 microseconds.
pub(crate) const DMA_PULSE_CYCLES: u32 = 1024;

/// A write of `v` to a channel's register at offset `o` clears RUN in
/// ChannelControl: the channel's interrupt line goes away.
#[inline]
pub(crate) fn clears_run(o: u32, v: u32) -> bool {
    o == 0 && v & 0x8000_0000 != 0 && v & 0x8000 == 0
}

/// A channel's interrupt line as [`pulse`] leaves it.
pub(crate) struct Pulse {
    /// The line is up.
    high: bool,
    /// A descriptor asked again while the line was still up.
    again: bool,
}

/// Start the interrupt pulse of `ch` if a descriptor asked for one (`line`:
/// the device cycles it has left).
#[inline]
pub(crate) fn pulse(ch: &mut dbdma::Channel, line: &mut u32) -> Pulse {
    let up = *line > 0;
    let asked = std::mem::take(&mut ch.irq);
    if asked {
        *line = DMA_PULSE_CYCLES;
    }
    Pulse {
        high: *line > 0,
        again: asked && up,
    }
}

/// `cycles` of a pulse go by; true when the pulse ends with them (a line
/// that was already low does not end again).
#[inline]
pub(crate) fn pulse_ends(line: &mut u32, cycles: u32) -> bool {
    if *line == 0 {
        return false;
    }
    *line = line.saturating_sub(cycles);
    *line == 0
}

/// A drive that is still working on its command, as its DBDMA channel
/// sees it: nothing to give or take yet.
pub(crate) struct BusyDrive<'a>(pub(crate) &'a mut ata::AtaChannel);

impl dbdma::DmaDevice for BusyDrive<'_> {
    fn dma_read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }

    fn dma_write(&mut self, _buf: &[u8]) -> usize {
        0
    }

    fn dma_done(&self) -> bool {
        false
    }

    fn dma_start(&mut self) {
        self.0.dma_start();
    }

    fn dma_status(&self) -> u8 {
        self.0.dma_status()
    }
}

/// The serial line as a DBDMA device: what is transmitted goes nowhere and
/// nothing is ever received. The channels exist because the Mac OS serial
/// driver (`SerialDMA`) starts a receive program when a port is opened and,
/// to see how far it got, sets FLUSH and waits for the channel to write
/// the status into the descriptor in flight; with no channel there it
/// waited for ever (seen when the Mac OS starts with Shift held).
pub(crate) struct SerialLine;

impl dbdma::DmaDevice for SerialLine {
    fn dma_read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }

    fn dma_write(&mut self, buf: &[u8]) -> usize {
        buf.len()
    }

    fn dma_done(&self) -> bool {
        false
    }
}

impl G3Bus {
    /// Bring a channel's interrupt input up to date. Every descriptor that
    /// asks gives the interrupt controller an edge, also while the last
    /// pulse is up: Mac OS X's ATA driver moves a long transfer in several
    /// programs, starts the next from the interrupt of the one before
    /// without clearing RUN, and waits for each one's interrupt (its
    /// Installer read packages for ever when the second was lost).
    pub(crate) fn set_pulse(&mut self, n: u32, line: Pulse) {
        if line.again {
            self.set_irq(n, false);
        }
        self.set_irq(n, line.high);
    }

    /// Let a cell's DBDMA channel move what its drive has or wants, and
    /// bring the cell's two interrupt inputs up to date.
    pub(crate) fn pump_ata(&mut self, cell: usize) {
        self.dma_maybe = true;
        let (drive_irq, dma_irq) = if cell == 0 {
            (irq::ATA0, irq::ATA0_DMA)
        } else {
            (irq::ATA1, irq::ATA1_DMA)
        };
        if self.ata_busy[cell] > 0 {
            // The drive is still at it: no data moves and its interrupt
            // is not out yet (one that the host has taken back by reading
            // the status register goes down at once).
            if !self.ata[cell].irq() {
                self.ata_line[cell] = false;
                self.set_irq(drive_irq, false);
            }
            self.ata_step[cell] = false;
            return;
        }
        self.ata_dma[cell].run(&mut self.ram, &mut self.ata[cell]);
        let level = self.ata[cell].irq();
        if level && !self.ata_line[cell] && self.ata_step[cell] {
            // A new assertion in answer to the host's access (the next
            // block of a PIO read, an ATAPI packet taken): a moment later.
            self.ata_step[cell] = false;
            self.ata_busy[cell] = ATA_STEP_CYCLES;
            return;
        }
        self.ata_step[cell] = false;
        self.ata_line[cell] = level;
        self.set_irq(drive_irq, level);
        // A descriptor's interrupt is a pulse, but one with a width: the
        // Mac OS nanokernel works from Heathrow's level register
        // (`level & enable`), and so does the 68k dispatcher that calls
        // the ATA Manager's DMA handler, so a zero-width pulse is never
        // seen there (the manager then reports error -9336 because it
        // neither got the interrupt nor finds the line high).
        let line = pulse(&mut self.ata_dma[cell], &mut self.ata_dma_line[cell]);
        self.set_pulse(dma_irq, line);
    }

    /// Run the MESH cell's DBDMA channel and bring its two interrupt
    /// lines up to date (the cell's is a level, the channel's a pulse like
    /// the ATA channels').
    pub(crate) fn pump_mesh(&mut self) {
        self.dma_maybe = true;
        self.mesh_dma
            .run(&mut self.ram, &mut self.mesh.dma(&mut self.scsi));
        let line = pulse(&mut self.mesh_dma, &mut self.mesh_dma_line);
        self.set_pulse(irq::MESH_DMA, line);
        let line = self.mesh.irq();
        self.set_irq(irq::MESH, line);
    }

    /// Run the floppy controller's DBDMA channel and bring its two
    /// interrupt lines up to date (the controller's is a level, the
    /// channel's a pulse).
    pub(crate) fn pump_fdc(&mut self) {
        self.dma_maybe = true;
        self.fdc_dma.run(&mut self.ram, &mut self.fdc);
        let line = pulse(&mut self.fdc_dma, &mut self.fdc_dma_line);
        self.set_pulse(irq::FDC_DMA, line);
        let line = self.fdc.irq();
        self.set_irq(irq::FDC, line);
    }

    /// Run the BMAC's DBDMA channels (frames out, frames in) and bring its
    /// three interrupt lines up to date.
    pub fn pump_bmac(&mut self) {
        self.dma_maybe = true;
        self.bmac_dma[0].run(&mut self.ram, &mut self.bmac.tx_dma());
        self.bmac_dma[1].run(&mut self.ram, &mut self.bmac.rx_dma());
        for ch in 0..2 {
            if self.bmac_dma[ch].irq {
                self.bmac_irqs[ch] += 1;
            }
            let line = pulse(&mut self.bmac_dma[ch], &mut self.bmac_dma_line[ch]);
            self.set_pulse([irq::BMAC_TX_DMA, irq::BMAC_RX_DMA][ch], line);
        }
        let line = self.bmac.irq();
        self.set_irq(irq::BMAC, line);
    }

    /// Run the sound cell's DBDMA channels as far as the codec takes (or
    /// gives) bytes at its sample rate, and bring their interrupt lines up
    /// to date (pulses, like the ATA channels').
    pub(crate) fn pump_sound(&mut self) {
        self.dma_maybe = true;
        // The output channel reads the ROM too: the start-up chime's
        // program and samples are there.
        let rom = Some((ROM_BASE, &self.rom[..]));
        self.sound_dma[0].run_rom(&mut self.ram, rom, &mut self.screamer.output());
        self.sound_dma[1].run(&mut self.ram, &mut self.screamer.input());
        for ch in 0..2 {
            let line = pulse(&mut self.sound_dma[ch], &mut self.sound_dma_line[ch]);
            self.set_pulse([irq::SOUND_OUT_DMA, irq::SOUND_IN_DMA][ch], line);
        }
    }
}
