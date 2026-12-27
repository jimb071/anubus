//! The 8500's two SCSI buses on Grand Central: MESH (`+0x18000`, the
//! internal Fast SCSI bus, interrupt 13, DBDMA channel 10 at `+0x8A00`) and
//! the 53C94 (`+0x10000`, "Curio", the external bus, interrupt 12, DBDMA
//! channel 0 at `+0x8000`). Each chip's registers are bytes 16 apart. The
//! targets on each bus are the disks of an [`Ncr5380`] used only for them
//! (`TntBus::internal`, `TntBus::external`). See docs/power-mac-8500.md,
//! "SCSI".

use mac_devices::dbdma::{Channel, DmaDevice};
use mac_devices::ncr53c96::Ncr53c96;
use mac_devices::Ncr5380;

use crate::{irq, TntBus, DMA_PULSE_CYCLES};

/// MESH's registers.
pub const MESH: u32 = 0x18000;
/// The 53C94's registers.
pub const CURIO: u32 = 0x10000;
/// The DBDMA channels: n at `0x8000 + 0x100 n`.
pub const DMA_BASE: u32 = 0x8000;
pub const MESH_DMA: u32 = DMA_BASE + 0xA00;
pub const CURIO_DMA: u32 = DMA_BASE;

/// The 53C94's DMA request in its channel's status (device bit `s5`).
pub const CURIO_DREQ: u8 = 0x20;

/// The 53C94 with its bus's targets, as its DBDMA channel sees it: bytes
/// through its DMA port while it asks for them (DREQ).
pub struct CurioDma<'a> {
    pub chip: &'a mut Ncr53c96,
    pub targets: &'a mut Ncr5380,
}

impl DmaDevice for CurioDma<'_> {
    fn dma_read(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() && self.chip.drq() {
            buf[n] = self.chip.dma_read();
            n += 1;
        }
        n
    }

    fn dma_write(&mut self, buf: &[u8]) -> usize {
        let mut n = 0;
        while n < buf.len() && self.chip.drq() {
            self.chip.dma_write(buf[n], self.targets);
            n += 1;
        }
        n
    }

    /// The chip has no way to end a descriptor: one ends at its count, or
    /// when the driver stops the channel (the Mac OS's driver waits for the
    /// chip's terminal count, then flushes the channel and clears RUN). A
    /// channel started before the chip's DMA command waits for it.
    fn dma_done(&self) -> bool {
        false
    }

    /// The chip's DMA request is the channel's status bit 5 (`s5`): the
    /// Mac OS's driver polls it after a DMA selection and only then
    /// programs the channel with the command bytes.
    fn dma_status(&self) -> u8 {
        if self.chip.drq() {
            CURIO_DREQ
        } else {
            0
        }
    }
}

/// The pieces of SCSI state that live in `TntBus`.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Scsi {
    pub mesh: mac_devices::mesh::Mesh,
    pub mesh_dma: Channel,
    pub curio: Ncr53c96,
    pub curio_dma: Channel,
    /// Cycles left of each DMA channel's interrupt pulse (MESH's, the
    /// 53C94's).
    mesh_dma_line: u32,
    curio_dma_line: u32,
}

impl Scsi {
    pub fn new() -> Scsi {
        Scsi {
            mesh: mac_devices::mesh::Mesh::new(),
            ..Scsi::default()
        }
    }
}

impl TntBus {
    /// A byte register of MESH or the 53C94, if `off` is one.
    pub(crate) fn scsi_read8(&mut self, off: u32) -> Option<u8> {
        let reg = ((off >> 4) & 15) as u8;
        let v = match off {
            MESH..=0x18FFF => self.scsi.mesh.read(reg, &mut self.internal),
            CURIO..=0x10FFF => self.scsi.curio.read(reg),
            _ => return None,
        };
        self.pump_scsi();
        Some(v)
    }

    pub(crate) fn scsi_write8(&mut self, off: u32, v: u8) -> bool {
        let reg = ((off >> 4) & 15) as u8;
        match off {
            MESH..=0x18FFF => self.scsi.mesh.write(reg, v, &mut self.internal),
            CURIO..=0x10FFF => self.scsi.curio.write(reg, v, &mut self.external),
            _ => return false,
        }
        self.pump_scsi();
        true
    }

    /// A DBDMA channel register (little-endian value), if `off` is in one
    /// of the two SCSI channels.
    pub(crate) fn scsi_dma_read(&mut self, off: u32) -> Option<u32> {
        let s = &mut self.scsi;
        Some(match off {
            MESH_DMA..=0x8AFF => s.mesh_dma.read(off & 0xFF, &s.mesh.dma(&mut self.internal)),
            CURIO_DMA..=0x80FF => s.curio_dma.read(
                off & 0xFF,
                &CurioDma {
                    chip: &mut s.curio,
                    targets: &mut self.external,
                },
            ),
            _ => return None,
        })
    }

    pub(crate) fn scsi_dma_write(&mut self, off: u32, v: u32) -> bool {
        let o = off & 0xFF;
        // RUN cleared: the channel's interrupt pulse goes away.
        let stop = o == 0 && v & 0x8000_0000 != 0 && v & 0x8000 == 0;
        let s = &mut self.scsi;
        match off {
            MESH_DMA..=0x8AFF => {
                if stop {
                    s.mesh_dma_line = 0;
                }
                s.mesh_dma
                    .write(o, v, &mut self.ram, &mut s.mesh.dma(&mut self.internal));
            }
            CURIO_DMA..=0x80FF => {
                if stop {
                    s.curio_dma_line = 0;
                }
                let dev = &mut CurioDma {
                    chip: &mut s.curio,
                    targets: &mut self.external,
                };
                s.curio_dma.write(o, v, &mut self.ram, dev);
            }
            _ => return false,
        }
        self.pump_scsi();
        true
    }

    /// Run both channels as far as their devices let them, and bring the
    /// four interrupt lines up to date.
    pub(crate) fn pump_scsi(&mut self) {
        let s = &mut self.scsi;
        s.mesh_dma
            .run(&mut self.ram, &mut s.mesh.dma(&mut self.internal));
        s.curio_dma.run(
            &mut self.ram,
            &mut CurioDma {
                chip: &mut s.curio,
                targets: &mut self.external,
            },
        );
        let mesh = std::mem::take(&mut s.mesh_dma.irq);
        if mesh {
            s.mesh_dma_line = DMA_PULSE_CYCLES;
        }
        let curio = std::mem::take(&mut s.curio_dma.irq);
        if curio {
            s.curio_dma_line = DMA_PULSE_CYCLES;
        }
        let pulses = [
            (irq::MESH_DMA, mesh, s.mesh_dma_line),
            (irq::CURIO_DMA, curio, s.curio_dma_line),
        ];
        let lines = [(irq::MESH, s.mesh.irq()), (irq::CURIO, s.curio.irq())];
        for (n, asked, line) in pulses {
            self.pulse_irq(n, asked, line);
        }
        for (n, level) in lines {
            self.set_irq(n, level);
        }
    }

    /// Time for the SCSI chips: MESH's selections, the DMA pulses.
    pub(crate) fn advance_scsi(&mut self, cycles: u32) {
        let s = &mut self.scsi;
        s.mesh.advance(cycles, &mut self.internal);
        s.mesh_dma_line = s.mesh_dma_line.saturating_sub(cycles);
        s.curio_dma_line = s.curio_dma_line.saturating_sub(cycles);
        self.pump_scsi();
    }

    /// RAM the two channels wrote since the last call (for the processor's
    /// instruction cache).
    pub fn take_dma_writes(&mut self) -> Vec<(u32, u32)> {
        let s = &mut self.scsi;
        let mut out = std::mem::take(&mut s.mesh_dma.wrote);
        out.append(&mut s.curio_dma.wrote);
        out
    }
}
