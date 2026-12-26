//! What is plugged into the bus: the SCSI disks on MESH, the ATA drives
//! of the I/O chip's cells and of the Blue and White G3's Ultra ATA
//! controller, and the frames on the Ethernet port.

use crate::{ata, yosemite, Board, G3Bus};

impl G3Bus {
    /// Attach a hard disk image at SCSI `id` (0-6) of the MESH bus.
    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.scsi.attach_disk(id, image);
    }

    /// Attach `drive` as `unit` (0 = master) of ATA bus `cell`: 0 and 1
    /// are the I/O chip's cells; 2 and 3 the two channels of the Blue and
    /// White G3's Ultra ATA controller
    /// ([`ULTRA_ATA_CELL`](crate::ULTRA_ATA_CELL); false on the Beige
    /// board, which has none).
    pub fn attach_drive(&mut self, cell: usize, unit: usize, drive: ata::Drive) -> bool {
        if cell < 2 {
            self.ata[cell].attach(unit, drive);
            return true;
        }
        match self.ultra_ata() {
            Some(c) if cell < 4 => {
                c.attach(cell - 2, unit, drive);
                true
            }
            _ => false,
        }
    }

    /// The Blue and White G3's Ultra ATA controller.
    pub fn ultra_ata(&mut self) -> Option<&mut mac_devices::cmd646::Cmd646> {
        if self.board != Board::Yosemite {
            return None;
        }
        self.slots.card(yosemite::ULTRA_ATA.dev)?.ata()
    }

    /// ATA bus `cell` as [`G3Bus::attach_drive`] numbers them.
    pub fn ata_bus(&self, cell: usize) -> Option<&ata::AtaChannel> {
        if cell < 2 {
            return self.ata.get(cell);
        }
        if self.board != Board::Yosemite {
            return None;
        }
        self.slots
            .card_ref(yosemite::ULTRA_ATA.dev)?
            .ata_ref()?
            .channels
            .get(cell - 2)
    }

    /// Every ATA bus of the board, in [`G3Bus::ata_bus`]'s order.
    pub(crate) fn ata_buses(&mut self) -> Vec<&mut ata::AtaChannel> {
        let mut buses: Vec<_> = self.ata.iter_mut().collect();
        if self.board == Board::Yosemite {
            if let Some(c) = self.slots.card(yosemite::ULTRA_ATA.dev) {
                buses.extend(c.ata().into_iter().flat_map(|c| c.channels.iter_mut()));
            }
        }
        buses
    }

    /// Attach a hard disk image to an ATA bus (`unit` 0 = master).
    pub fn attach_disk(&mut self, cell: usize, unit: usize, image: Vec<u8>) {
        self.attach_drive(cell, unit, ata::Drive::disk(image));
    }

    /// Attach a hard disk that lives in a sparse image file to an ATA cell:
    /// its sectors are read and written in the file.
    pub fn attach_sparse_disk(
        &mut self,
        cell: usize,
        unit: usize,
        image: mac_core::sparse::SparseImage,
    ) {
        self.attach_drive(cell, unit, ata::Drive::sparse_disk(image));
    }

    /// Attach a CD-ROM drive to an ATA cell, with a disc image or empty.
    pub fn attach_cdrom(&mut self, cell: usize, unit: usize, image: Option<Vec<u8>>) {
        self.attach_drive(cell, unit, ata::Drive::cdrom(image));
    }

    /// Hand the guest a frame from the network (it waits in the controller
    /// for a receive descriptor).
    pub fn enet_receive(&mut self, frame: &[u8]) {
        self.bmac.receive(frame);
        self.pump_bmac();
    }

    /// Frames the guest sent since the last call.
    pub fn enet_take_sent(&mut self) -> Vec<Vec<u8>> {
        self.bmac.take_sent()
    }
}
