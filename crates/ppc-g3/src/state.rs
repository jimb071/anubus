//! Save states: the whole machine as bytes and back.

use crate::{ata, BeigeG3, Board, G3Bus};
use ppc_core::Cpu;

/// What a saved state starts with.
// 7: the processor gained the model and the vector registers.
// 8: the PCI slots, and the expansion ROM register in configuration spaces.
// 9: a Voodoo4/5 in a slot is saved with its memory, its 3D engine and
//    its second chip, a Voodoo2 with its buffers and texture memory, a
//    Rage 128 card with its memory. Nothing else changed, so a format 8
//    state without those cards still loads.
// 10 (`A`): the Anubus display's 3D engine, the on-board video left
//    out. A card's saved layout has no field names, so a state of an older
//    format is refused whole rather than read wrongly from that card on.
// 11 (`B`): the board (the Blue and White G3's bridge and the I/O chip's
//    base), Cuda's delayed answer, the Burgundy codec's registers.
const STATE_MAGIC: &[u8; 8] = b"G3BEIGEC";

/// A checksum that ties a saved state to its ROM.
fn rom_sum(rom: &[u8]) -> u32 {
    rom.iter().enumerate().fold(rom.len() as u32, |a, (i, &b)| {
        a.rotate_left(5) ^ u32::from(b).wrapping_add(i as u32)
    })
}

impl BeigeG3 {
    /// The whole machine as bytes: the processor, RAM, every device and
    /// the hard disk images. Not included: the ROM (the state is tied to
    /// it by a checksum), CD images (the discs in the drives stay), and
    /// what a 3dfx card's GPU rasteriser holds: call
    /// [`BeigeG3::sync_rasterisers`] first to bring that into the card's
    /// memory.
    pub fn save_state(&self) -> Vec<u8> {
        // (Four drives, or eight with the Ultra ATA controller's.)
        let disks: Vec<Option<&Vec<u8>>> = (0..4)
            .filter_map(|cell| self.bus.ata_bus(cell))
            .flat_map(|c| c.drives.iter())
            .map(|d| {
                d.as_ref()
                    .filter(|d| d.kind == ata::Kind::Disk)
                    .and_then(|d| d.image.as_ref())
            })
            .collect();
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&rom_sum(&self.bus.rom).to_le_bytes());
        out.extend(
            postcard::to_stdvec(&(&self.cpu, &self.bus, self.resets, disks))
                .expect("state serializes"),
        );
        out
    }

    /// Before [`BeigeG3::save_state`]: what the 3dfx cards' GPU
    /// rasterisers drew, brought into the cards' memory.
    pub fn sync_rasterisers(&mut self) {
        self.bus.slots.sync_rasterisers();
    }

    /// Restore what [`BeigeG3::save_state`] saved. The ROM must be the one
    /// the state was saved with; the drives keep their CD images (a drive
    /// that held a disc then and is empty now stays empty).
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let body = mac_core::state::strip_magic(data, STATE_MAGIC)?;
        let (sum, body) = body.split_at_checked(4).ok_or("the state is cut short")?;
        if sum != rom_sum(&self.bus.rom).to_le_bytes() {
            return Err("the state was saved with a different ROM".into());
        }
        type Parts = (Cpu, G3Bus, u32, Vec<Option<Vec<u8>>>);
        let (mut cpu, mut bus, resets, disks): Parts =
            postcard::from_bytes(body).map_err(|e| format!("the state does not load: {e}"))?;
        if bus.board != self.bus.board {
            // The ROM check says so for real ROMs; this holds for any.
            return Err("the state was saved on the other Power Macintosh G3 board".into());
        }
        if cpu.model != self.cpu.model {
            // (A Blue and White G3's state and a G4's on the same board.)
            return Err("the state was saved with another processor".into());
        }
        cpu.flush_tlb();
        // The JIT switch is the session's, not the state's.
        cpu.use_jit = self.cpu.use_jit;
        bus.rom = std::mem::take(&mut self.bus.rom);
        bus.trace_io = self.bus.trace_io;
        // A Voodoo2 keeps the rasteriser it drew with (not in the state).
        bus.slots.adopt_rasterisers(&self.bus.slots);
        let mut disks = disks.into_iter();
        for (c, old) in bus.ata_buses().into_iter().zip(self.bus.ata_buses()) {
            for (d, old) in c.drives.iter_mut().zip(old.drives.iter_mut()) {
                let saved = disks.next().flatten();
                let Some(d) = d else { continue };
                // A disk in a sparse image file stays where it is (its
                // sectors are in the file, not in the state).
                if let Some(o) = old.as_mut().filter(|o| o.kind == d.kind) {
                    d.sparse = std::mem::take(&mut o.sparse);
                }
                d.image = match d.kind {
                    // (A state from before the Ultra ATA controller's
                    // disks were saved: the one attached stays.)
                    ata::Kind::Disk => saved.or_else(|| old.as_mut().and_then(|o| o.image.take())),
                    ata::Kind::CdRom => old
                        .as_mut()
                        .filter(|o| o.kind == ata::Kind::CdRom)
                        .and_then(|o| o.image.take()),
                };
            }
        }
        self.cpu = cpu;
        self.bus = bus;
        self.cpu.thermal_750 = self.bus.board == Board::Yosemite;
        self.resets = resets;
        Ok(())
    }
}
