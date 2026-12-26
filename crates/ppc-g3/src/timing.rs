//! Time on the bus: the processor's rate, when the devices need short
//! steps, and the device update that advances every cell and refreshes
//! Heathrow's interrupt inputs.

use crate::dma::pulse_ends;
use crate::{irq, Board, G3Bus, FRAME_CYCLES, REAL_MIPS};

/// Idle time (68k bus cycles, see `G3Bus::advance`) before the next typed
/// serial byte is delivered.
const SERIAL_QUIET_CYCLES: u32 = 6_000;

impl G3Bus {
    /// Instructions per guest second (in millions) right now: `mips`, or
    /// the real machine's rate while a sound is starting.
    pub fn effective_mips(&self) -> u32 {
        if self.sound_boost > 0 {
            self.mips.max(REAL_MIPS)
        } else {
            self.mips.max(1)
        }
    }

    /// True while something here is timed more finely than the long
    /// device step allows (see [`BeigeG3::slice`](crate::BeigeG3::slice)):
    /// a byte or a packet between the Mac and Cuda (ADB, the clock, PRAM),
    /// an interrupt pulse of a DBDMA channel still high, an ATA drive busy
    /// with a command, a SCSI selection on MESH, a byte on either serial
    /// line (being sent, or typed and not yet read), frames waiting in the
    /// Ethernet controller, and the start of a sound.
    pub fn timing_busy(&self) -> bool {
        self.cuda.busy()
            || self.sound_boost > 0
            || self.mesh_dma_line > 0
            || self.fdc_dma_line > 0
            || self.bmac_dma_line != [0; 2]
            || self.ata_dma_line != [0; 2]
            || self.sound_dma_line != [0; 2]
            || self.scc_dma_line != [0; 4]
            || self.ata_busy != [0; 2]
            || self.mesh.selecting()
            || self.bmac.pending() > 0
            || self.scc.tx_busy(0)
            || self.scc.tx_busy(1)
            || self.serial_outstanding.is_some()
            || !self.serial_in.is_empty()
    }

    /// Advance the devices by `instructions` CPU instructions and refresh the
    /// interrupt inputs.
    pub fn advance(&mut self, instructions: u32) {
        // The SCC and VIA think in 68k bus cycles (7.8 MHz); a G3 retires
        // about 266 M instructions a second.
        self.scc_accum += u64::from(instructions) * 7_834;
        let per = u64::from(self.effective_mips()) * 1000;
        let cycles = (self.scc_accum / per) as u32;
        self.scc_accum %= per;
        if cycles > 0 {
            self.sound_boost = self.sound_boost.saturating_sub(cycles);
            self.scc.advance(cycles);
            self.via.advance(cycles);
            self.cuda.advance(cycles, &mut self.via);
            self.cuda.tick_clock(cycles);
            let selecting = self.mesh.selecting();
            self.mesh.advance(cycles, &mut self.scsi);
            // Mac OS X's channel program waits for the selection.
            if selecting && !self.mesh.selecting() {
                self.pump_mesh();
            }
            // A selection that resolved raises the cell's line now, not
            // at the driver's next access.
            let line = self.mesh.irq();
            self.set_irq(irq::MESH, line);
            if pulse_ends(&mut self.mesh_dma_line, cycles) {
                self.set_irq(irq::MESH_DMA, false);
            }
            if pulse_ends(&mut self.fdc_dma_line, cycles) {
                self.set_irq(irq::FDC_DMA, false);
            }
            for ch in 0..2 {
                if pulse_ends(&mut self.bmac_dma_line[ch], cycles) {
                    self.set_irq([irq::BMAC_TX_DMA, irq::BMAC_RX_DMA][ch], false);
                }
            }
            if self.bmac.pending() > 0 {
                // Frames waiting for the guest's receive program.
                self.pump_bmac();
            }
            if !self.slots.is_empty() {
                self.slots.advance(cycles, &mut self.ram);
                self.dma_maybe = true;
            }
            self.frame_accum += cycles;
            while self.frame_accum >= FRAME_CYCLES {
                self.frame_accum -= FRAME_CYCLES;
                self.frames += 1;
                if let Some(ati) = self.ati.as_mut() {
                    ati.vblank();
                }
            }
            for cell in 0..2 {
                if self.ata_busy[cell] > 0 {
                    self.ata_busy[cell] = self.ata_busy[cell].saturating_sub(cycles);
                    if self.ata_busy[cell] == 0 {
                        self.pump_ata(cell);
                    }
                }
                if pulse_ends(&mut self.ata_dma_line[cell], cycles) {
                    self.set_irq([irq::ATA0_DMA, irq::ATA1_DMA][cell], false);
                }
            }
            for ch in 0..2 {
                if pulse_ends(&mut self.sound_dma_line[ch], cycles) {
                    self.set_irq([irq::SOUND_OUT_DMA, irq::SOUND_IN_DMA][ch], false);
                }
            }
            for ch in 0..4 {
                if pulse_ends(&mut self.scc_dma_line[ch], cycles) {
                    self.set_irq(irq::SCC_DMA + ch as u32, false);
                }
            }
            // The codec takes the output channel's frames (and fills the
            // input channel's) at its sample rate.
            let (out, inp) = (self.sound_dma[0].running(), self.sound_dma[1].running());
            if self.screamer.advance(cycles, out, inp) {
                self.pump_sound();
            }
            self.serial_quiet = self.serial_quiet.saturating_add(cycles);
            if self.serial_outstanding.is_none()
                && self.serial_quiet >= SERIAL_QUIET_CYCLES
                && self.scc.rx_enabled(1)
            {
                if let Some(b) = self.serial_in.pop_front() {
                    self.scc.push_rx_bytes(1, &[b]);
                    self.serial_outstanding = Some(b);
                }
            }
        }
        let scc = self.scc.irq();
        self.set_irq(irq::SCC_A, scc);
        let via = self.via.irq();
        self.set_irq(irq::VIA, via);
        let mesh = self.mesh.irq();
        self.set_irq(irq::MESH, mesh);
        // The built-in video chip has an input of its own on the Beige
        // board only: on the Blue and White the same input is the 66 MHz
        // slot's, and driving it low here would make a new edge of a card's
        // line at every update (an interrupt the nanokernel acknowledges
        // without a handler for it then comes back for ever).
        if self.board == Board::Gossamer {
            let video = self.ati.as_ref().is_some_and(|a| a.irq());
            self.set_irq(irq::VIDEO, video);
        }
        for i in 0..self.slots.cards.len() {
            let p = &self.slots.cards[i];
            let (n, line) = (p.irq, p.card.card().irq());
            self.set_irq(n, line);
        }
    }
}
