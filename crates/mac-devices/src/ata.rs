//! An ATA channel of the Heathrow Mac I/O chip with up to two drives: ATA
//! hard disks (512-byte sectors, backed by a raw image) and ATAPI CD-ROM
//! drives (2048-byte sectors, backed by an ISO/HFS image).
//!
//! Register layout as the Mac sees it (offsets within the cell, registers 16
//! bytes apart): `0x00` data (16 bits: the two bytes in the order they are
//! on the disk), `0x10` error / features, `0x20` sector count, `0x30` LBA
//! low, `0x40` LBA mid, `0x50` LBA high, `0x60` device, `0x70` status /
//! command, `0x160` alternate status / device control, `0x200` the timing
//! configuration (a 32-bit latch).
//!
//! Transfers are PIO through the data register, or DMA through the cell's
//! DBDMA channel ([`crate::dbdma::DmaDevice`]).

use crate::dbdma::DmaDevice;

/// How long a drive takes over a command, in device cycles (7,833,600 a
/// second): half a millisecond from the write of the command register until
/// its DBDMA channel moves data and its interrupt reaches the interrupt
/// controller. A machine applies it; a command that completes on the spot
/// broke Mac OS 9's pager (see docs/ppc-g3.md).
pub const ATA_COMMAND_CYCLES: u32 = 3_917;

/// The same for the steps inside a command (the next block of a PIO
/// transfer, an ATAPI packet's data): 50 microseconds.
pub const ATA_STEP_CYCLES: u32 = 392;

/// How long a drive takes over its status after the last byte of a DMA
/// transfer, before it interrupts: half a millisecond. The host's DBDMA
/// channel is done, and says so, before the drive is. Mac OS 8.5's ATA
/// driver fails a read whose completion overtakes the channel's interrupt
/// (see docs/ppc-g3.md, "Mac OS 8.5 installs").
pub const ATA_STATUS_CYCLES: u32 = 3_917;

/// Status register bits.
pub mod st {
    pub const BSY: u8 = 0x80;
    pub const DRDY: u8 = 0x40;
    pub const DF: u8 = 0x20;
    pub const DSC: u8 = 0x10;
    pub const DRQ: u8 = 0x08;
    pub const ERR: u8 = 0x01;
}

/// Error register: command aborted.
pub const ABRT: u8 = 0x04;

/// Bytes per ATA sector and per CD-ROM block.
pub const SECTOR: usize = 512;
pub const CD_BLOCK: usize = 2048;
/// The most blocks a CD holds (80 minutes, 703 MiB). A disc with more is
/// a DVD: the drive then answers as a DVD-ROM drive (see [`Drive::is_dvd`]).
pub const CD_MAX_BLOCKS: u64 = 360_000;
/// The first sector number of a DVD's data area.
const DVD_DATA_START: u64 = 0x03_0000;
/// The most blocks of one DVD layer (4.7 GB).
const DVD_LAYER_BLOCKS: u64 = 2_298_496;

/// What a drive is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    Disk,
    CdRom,
}

/// A hard disk whose sectors live in a sparse image file
/// (`mac_core::sparse`), read and written in place: a 2 GB disk is not
/// 2 GB of memory. A clone is another handle on the same file.
#[derive(Debug, Default)]
pub struct Backing(pub Option<mac_core::sparse::SparseImage>);

impl Clone for Backing {
    fn clone(&self) -> Backing {
        Backing(self.0.as_ref().and_then(|s| s.try_clone().ok()))
    }
}

/// A drive on the channel.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Drive {
    pub kind: Kind,
    /// The medium (a CD-ROM drive may be empty).
    #[serde(skip)]
    pub image: Option<Vec<u8>>,
    /// A hard disk in a sparse image file instead of `image`.
    #[serde(skip)]
    pub sparse: Backing,
    /// The image was written to.
    pub dirty: bool,
    /// Sectors (or CD blocks) read and written so far.
    pub blocks_read: u64,
    pub blocks_written: u64,
    /// ATAPI sense data: key, additional code, qualifier.
    sense: (u8, u8, u8),
    /// A new disc was put in: the next command reports unit attention.
    attention: bool,
    /// PREVENT MEDIUM REMOVAL is in force.
    pub locked: bool,
    /// The multiword DMA mode SET FEATURES selected.
    dma_mode: u8,
    multiple: u8,
    /// A CD-ROM drive's audio player (a disc with audio tracks plays
    /// through it).
    #[serde(default)]
    pub audio: crate::cd_audio::CdPlayer,
}

impl Drive {
    /// A hard disk holding `image` (padded to whole sectors).
    pub fn disk(mut image: Vec<u8>) -> Drive {
        let n = image.len().div_ceil(SECTOR).max(1) * SECTOR;
        image.resize(n, 0);
        Drive::new(Kind::Disk, Some(image))
    }

    /// A hard disk that is a sparse image file, used in place.
    pub fn sparse_disk(image: mac_core::sparse::SparseImage) -> Drive {
        Drive {
            sparse: Backing(Some(image)),
            ..Drive::new(Kind::Disk, None)
        }
    }

    /// A CD-ROM drive with `image` in it (padded to whole blocks), or empty.
    pub fn cdrom(image: Option<Vec<u8>>) -> Drive {
        let image = image.map(|mut i| {
            let n = i.len().div_ceil(CD_BLOCK).max(1) * CD_BLOCK;
            i.resize(n, 0);
            i
        });
        Drive::new(Kind::CdRom, image)
    }

    /// A CD-ROM or DVD-ROM drive whose disc is a sparse image file, read
    /// in place (a disc of several gigabytes without that much memory).
    pub fn cdrom_sparse(image: mac_core::sparse::SparseImage) -> Drive {
        Drive {
            sparse: Backing(Some(image)),
            ..Drive::new(Kind::CdRom, None)
        }
    }

    /// There is a medium (a hard disk always has one).
    pub fn present(&self) -> bool {
        self.image.is_some() || self.sparse.0.is_some()
    }

    /// The disc in the drive is a DVD: larger than any CD. The drive's
    /// identity follows its disc: with a DVD in it, INQUIRY, the
    /// capabilities page, GET CONFIGURATION and READ DVD STRUCTURE are a
    /// DVD-ROM drive's; with a CD or empty it is the CD-ROM drive it
    /// always was.
    pub fn is_dvd(&self) -> bool {
        self.kind == Kind::CdRom && self.blocks() > CD_MAX_BLOCKS
    }

    /// `len` bytes of the medium from block `lba` (of `unit` bytes). The
    /// byte offset is 64 bits wide: block 2,097,152 of a DVD is at 4 GiB.
    fn read_blocks(&self, lba: u64, unit: usize, len: usize) -> Option<Vec<u8>> {
        let at = lba.checked_mul(unit as u64)?;
        match &self.sparse.0 {
            Some(s) => {
                let mut buf = vec![0u8; len];
                s.read_at(at, &mut buf).ok()?;
                Some(buf)
            }
            None => {
                let at = usize::try_from(at).ok()?;
                Some(self.image.as_ref()?.get(at..at.checked_add(len)?)?.to_vec())
            }
        }
    }

    fn new(kind: Kind, image: Option<Vec<u8>>) -> Drive {
        Drive {
            kind,
            image,
            sparse: Backing(None),
            dirty: false,
            blocks_read: 0,
            blocks_written: 0,
            sense: (0, 0, 0),
            attention: false,
            locked: false,
            dma_mode: 2,
            multiple: 0,
            audio: Default::default(),
        }
    }

    /// The drive after a hardware reset of the machine: the medium, the
    /// record that it was written and the counters stay; the sense data, a
    /// pending unit attention, the removal lock and the modes SET FEATURES
    /// and SET MULTIPLE chose are forgotten.
    pub fn power_on(&mut self) {
        self.sense = (0, 0, 0);
        self.attention = false;
        self.locked = false;
        self.dma_mode = 2;
        self.multiple = 0;
        self.audio.stop();
    }

    /// Sectors of a disk, blocks of a disc.
    pub fn blocks(&self) -> u64 {
        let unit = if self.kind == Kind::Disk {
            SECTOR
        } else {
            CD_BLOCK
        };
        match &self.sparse.0 {
            Some(s) => s.len() / unit as u64,
            None => self.image.as_ref().map_or(0, |i| (i.len() / unit) as u64),
        }
    }

    /// Change the disc of a CD-ROM drive (`None` = eject). Refused while the
    /// host has locked the tray.
    pub fn change_disc(&mut self, image: Option<Vec<u8>>) -> bool {
        if self.kind != Kind::CdRom || self.locked {
            return false;
        }
        *self = Drive {
            attention: image.is_some(),
            ..Drive::cdrom(image)
        };
        true
    }

    /// IDENTIFY DEVICE / IDENTIFY PACKET DEVICE data.
    fn identify(&self) -> Vec<u8> {
        let mut w = [0u16; 256];
        // ATA strings are stored with the two bytes of each word swapped.
        let text = |w: &mut [u16], s: &str| {
            let mut b = s.as_bytes().to_vec();
            b.resize(w.len() * 2, b' ');
            for (i, word) in w.iter_mut().enumerate() {
                *word = u16::from(b[2 * i]) << 8 | u16::from(b[2 * i + 1]);
            }
        };
        text(&mut w[23..27], "1.0");
        w[49] = 0x0300; // LBA and DMA
        w[53] = 0x0007;
        w[63] = 0x0007 | (0x0100 << self.dma_mode.min(2)); // multiword DMA 0-2
        w[64] = 0x0003; // PIO 3 and 4
        w[80] = 0x007E; // ATA-1 to ATA-6
        match self.kind {
            Kind::Disk => {
                let total = self.blocks();
                let lba28 = total.min(0x0FFF_FFFF) as u32;
                let cyl = (total / (16 * 63)).min(16383) as u16;
                w[0] = 0x0040; // a fixed disk
                w[1] = cyl;
                w[3] = 16;
                w[6] = 63;
                text(&mut w[10..20], "MC0000000001");
                text(&mut w[27..47], "MAC-CLASSIC HARDDISK");
                w[47] = 0x8010; // READ/WRITE MULTIPLE up to 16 sectors
                w[54] = cyl;
                w[55] = 16;
                w[56] = 63;
                let chs = u32::from(cyl) * 16 * 63;
                w[57] = chs as u16;
                w[58] = (chs >> 16) as u16;
                w[59] = 0x0100 | u16::from(self.multiple);
                w[60] = lba28 as u16;
                w[61] = (lba28 >> 16) as u16;
                // 48-bit addressing and FLUSH CACHE.
                w[83] = 0x7400;
                w[86] = 0x3400;
                for i in 0..4 {
                    w[100 + i] = (total >> (16 * i)) as u16;
                }
            }
            Kind::CdRom => {
                // ATAPI, CD-ROM (type 5), removable, 12-byte packets.
                w[0] = 0x85C0;
                text(&mut w[10..20], "MC0000000002");
                text(
                    &mut w[27..47],
                    if self.is_dvd() {
                        "MAC-CLASSIC DVD-ROM"
                    } else {
                        "MAC-CLASSIC CD-ROM"
                    },
                );
            }
        }
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
}

/// What the data register (or the DMA channel) is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Xfer {
    Idle,
    /// PIO data in: `block` bytes per DRQ block.
    PioIn {
        block: usize,
    },
    /// PIO data out to sectors from `lba`.
    PioOut {
        lba: u64,
        block: usize,
    },
    /// The 12 packet bytes of an ATAPI command.
    Packet,
    /// DMA to the host, or from the host to sectors from `lba`.
    DmaIn,
    DmaOut {
        lba: u64,
    },
    /// WRITE BUFFER: 512 bytes into the drive's sector buffer.
    BufferOut,
}

/// One ATA channel.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AtaChannel {
    pub drives: [Option<Drive>; 2],
    feature: u8,
    error: u8,
    count: u8,
    lba: [u8; 3],
    device: u8,
    /// The status register of each drive.
    status: [u8; 2],
    control: u8,
    /// The previous values of count and the LBA registers (the high-order
    /// bytes of a 48-bit command).
    hob: [u8; 4],
    irq: bool,
    xfer: Xfer,
    buf: Vec<u8>,
    pos: usize,
    /// ATAPI: the transfer of the current packet goes through DMA, and the
    /// most bytes per PIO block the host accepts.
    packet_dma: bool,
    byte_limit: usize,
    /// The PIO transfer in progress is plain ATA data (IDENTIFY PACKET
    /// DEVICE), not the data phase of a packet.
    plain_pio: bool,
    /// A DMA transfer has run to its end since the last command.
    dma_finished: bool,
    /// The timing configuration register (latched).
    pub timing: u32,
    /// Commands taken: (drive, command), the last 64 (diagnostics).
    #[serde(skip)]
    pub log: Vec<(u8, u8)>,
    /// The first 64 commands each drive was given (diagnostics).
    #[serde(skip)]
    pub first: [Vec<u8>; 2],
    /// ATAPI packets taken, the last 2048 to 4096 (diagnostics).
    #[serde(skip)]
    pub packets: Vec<[u8; 12]>,
    /// Commands that ended in an error: (drive, ATA command or ATAPI
    /// operation code, sense key, additional sense code; 0 and 0 for a
    /// plain ATA abort), the last 64 (diagnostics: the desktop's console
    /// shows new ones).
    #[serde(skip)]
    pub errors: std::collections::VecDeque<(u8, u8, u8, u8)>,
    /// Errors in all.
    #[serde(skip)]
    pub error_count: u64,
    /// Writes stored: (drive, first sector, sectors), the last 256
    /// (diagnostics).
    #[serde(skip)]
    pub write_log: std::collections::VecDeque<(u8, u64, u32)>,
    /// Read every write back from the image and compare (diagnostics: a
    /// check that the image keeps what the guest wrote). A difference is
    /// counted in `write_mismatches` and noted as an error with sense key
    /// `0xFF`.
    #[serde(skip)]
    pub verify_writes: bool,
    #[serde(skip)]
    pub write_mismatches: u64,
    /// The drive's sector buffer (WRITE BUFFER / READ BUFFER). Not saved:
    /// the hosts use it as a test pattern within one exchange.
    #[serde(skip)]
    sector_buffer: Vec<u8>,
    /// The registers of the drive that is not selected. Each drive has its
    /// own: what the host writes reaches both, what a drive puts there
    /// (its signature after a reset, an error) only its own. Not saved
    /// (the format is older than it): after a load, until the next reset,
    /// both read alike, which only a host looking for drives would see.
    #[serde(skip)]
    other: Option<TaskFile>,
}

/// The registers a drive answers with.
#[derive(Clone, Copy, Debug)]
struct TaskFile {
    error: u8,
    count: u8,
    lba: [u8; 3],
}

impl TaskFile {
    /// After a reset: sector count 1, LBA low 1 and the drive's type in LBA
    /// mid/high (`$EB14` for an ATAPI drive), diagnostics passed.
    fn signature(drive: Option<&Drive>) -> TaskFile {
        let lba = match drive.map(|d| d.kind) {
            Some(Kind::CdRom) => [1, 0x14, 0xEB],
            _ => [1, 0, 0],
        };
        TaskFile {
            error: 1,
            count: 1,
            lba,
        }
    }
}

impl Default for AtaChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl AtaChannel {
    pub fn new() -> AtaChannel {
        let mut c = AtaChannel {
            drives: [None, None],
            feature: 0,
            error: 0,
            count: 0,
            lba: [0; 3],
            device: 0xA0,
            status: [0; 2],
            control: 0,
            hob: [0; 4],
            irq: false,
            xfer: Xfer::Idle,
            buf: Vec::new(),
            pos: 0,
            packet_dma: false,
            byte_limit: 0xFFFE,
            plain_pio: false,
            dma_finished: false,
            timing: 0,
            log: Vec::new(),
            errors: std::collections::VecDeque::new(),
            error_count: 0,
            write_log: std::collections::VecDeque::new(),
            verify_writes: false,
            write_mismatches: 0,
            sector_buffer: Vec::new(),
            other: None,
            first: [Vec::new(), Vec::new()],
            packets: Vec::new(),
        };
        c.reset();
        c
    }

    /// Put `drive` at position 0 (master) or 1 (slave).
    pub fn attach(&mut self, unit: usize, drive: Drive) {
        self.drives[unit & 1] = Some(drive);
        self.reset();
    }

    fn st_mut(&mut self) -> &mut u8 {
        let u = self.unit();
        &mut self.status[u]
    }

    fn unit(&self) -> usize {
        usize::from(self.device & 0x10 != 0)
    }

    fn drive(&mut self) -> Option<&mut Drive> {
        let u = self.unit();
        self.drives[u].as_mut()
    }

    /// The task file and transfer as they stand (diagnostics).
    pub fn describe(&self) -> String {
        format!(
            "status {:02X?} error {:02X} count {:02X} lba {:02X?} device {:02X} control {:02X} irq {} xfer {:?} pos {}/{} packet_dma {} dma_finished {} last commands {:02X?}",
            self.status,
            self.error,
            self.count,
            self.lba,
            self.device,
            self.control,
            self.irq,
            self.xfer,
            self.pos,
            self.buf.len(),
            self.packet_dma,
            self.dma_finished,
            &self.log[self.log.len().saturating_sub(6)..]
        )
    }

    /// The interrupt line (INTRQ, masked by nIEN in the control register).
    pub fn irq(&self) -> bool {
        self.irq && self.control & 2 == 0
    }

    /// Hardware or software reset: each drive shows its signature.
    pub fn reset(&mut self) {
        self.xfer = Xfer::Idle;
        self.buf.clear();
        self.pos = 0;
        self.irq = false;
        self.error = 1;
        self.feature = 0;
        self.hob = [0; 4];
        self.device &= 0x10;
        for (u, d) in self.drives.iter().enumerate() {
            // A packet device keeps DRDY clear until its first command.
            self.status[u] = match d.as_ref().map(|d| d.kind) {
                Some(Kind::Disk) => st::DRDY | st::DSC,
                _ => 0,
            };
        }
        self.signature();
        self.other = Some(TaskFile::signature(self.drives[self.unit() ^ 1].as_ref()));
    }

    /// The selected drive's IDENTIFY data with word 93, the result of the
    /// last hardware reset, filled in from the cable: device 0 reports
    /// whether it saw device 1 (DASP-), device 1 that it is there.
    fn identify_data(&self) -> Vec<u8> {
        let Some(d) = self.drives[self.unit()].as_ref() else {
            return Vec::new();
        };
        let mut data = d.identify();
        // Bit 14 set, bit 15 clear: the word is valid; bits 2-1 = 01: the
        // device number was set with a jumper.
        let w93: u16 = if self.unit() == 0 {
            // Bit 3: diagnostics passed; bit 5: device 1 asserted DASP-;
            // bit 6: device 0 answers for device 1 (none there).
            let slave = self.drives[1].is_some();
            0x4000 | 0x000B | if slave { 0x0020 } else { 0x0040 }
        } else {
            // Bits 8-12: device 1 (bit 11: it asserted PDIAG-).
            0x4000 | 0x0B00
        };
        data[186..188].copy_from_slice(&w93.to_le_bytes());
        data
    }

    /// The selected drive's type in its registers, as after a reset (the
    /// error register is left alone).
    fn signature(&mut self) {
        let t = TaskFile::signature(self.drives[self.unit()].as_ref());
        (self.count, self.lba) = (t.count, t.lba);
    }

    /// The device register: the other drive's registers come up when it is
    /// selected.
    fn select(&mut self, v: u8) {
        let was = self.unit();
        self.device = v;
        if self.unit() != was {
            if let Some(o) = &mut self.other {
                std::mem::swap(&mut o.error, &mut self.error);
                std::mem::swap(&mut o.count, &mut self.count);
                std::mem::swap(&mut o.lba, &mut self.lba);
            }
        }
    }

    /// Read a register: `reg` 0-7 are the task file, `0x16` the alternate
    /// status.
    pub fn read(&mut self, reg: u8) -> u8 {
        // Nothing drives the bus for an absent drive.
        if self.drives[self.unit()].is_none() {
            return match reg {
                6 => self.device,
                _ => 0,
            };
        }
        match reg {
            0 => self.data_read(),
            1 => self.error,
            2 => self.count,
            3..=5 => self.lba[usize::from(reg - 3)],
            6 => self.device,
            7 => {
                // Reading the status acknowledges the interrupt.
                self.irq = false;
                self.status[self.unit()]
            }
            0x16 => self.status[self.unit()],
            _ => 0,
        }
    }

    /// Write a register: `reg` 0-7 are the task file, `0x16` device control.
    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0 => self.data_write(v),
            1 => self.feature = v,
            2 => {
                self.hob[0] = self.count;
                self.count = v;
                if let Some(o) = &mut self.other {
                    o.count = v;
                }
            }
            3..=5 => {
                let i = usize::from(reg - 3);
                self.hob[1 + i] = self.lba[i];
                self.lba[i] = v;
                if let Some(o) = &mut self.other {
                    o.lba[i] = v;
                }
            }
            6 => self.select(v),
            7 => self.command(v),
            0x16 => {
                let was = self.control;
                self.control = v;
                // SRST: a software reset when the bit goes back to 0.
                if was & 4 != 0 && v & 4 == 0 {
                    self.reset();
                } else if v & 4 != 0 {
                    self.status = [st::BSY; 2];
                    self.xfer = Xfer::Idle;
                }
            }
            _ => {}
        }
    }

    // ---- the data register ---------------------------------------------------

    fn data_read(&mut self) -> u8 {
        let Xfer::PioIn { block } = self.xfer else {
            return 0;
        };
        let v = self.buf.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pio_in_done();
        } else if self.pos.is_multiple_of(block) {
            // The next block is ready: another interrupt.
            self.next_pio_block(block);
        }
        v
    }

    /// Announce the next block of a PIO data-in transfer.
    fn next_pio_block(&mut self, block: usize) {
        if self.is_atapi() {
            let n = (self.buf.len() - self.pos).min(block);
            self.lba[1] = n as u8;
            self.lba[2] = (n >> 8) as u8;
            self.count = 2; // data to the host
        }
        *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
        self.irq = true;
    }

    fn pio_in_done(&mut self) {
        self.xfer = Xfer::Idle;
        self.buf.clear();
        self.pos = 0;
        *self.st_mut() = st::DRDY | st::DSC;
        if self.is_atapi() && !std::mem::take(&mut self.plain_pio) {
            // An ATAPI command ends with its own interrupt: status, no data.
            self.count = 3;
            self.irq = true;
        }
    }

    fn data_write(&mut self, v: u8) {
        match self.xfer {
            Xfer::Packet => {
                self.buf.push(v);
                if self.buf.len() == 12 {
                    let mut p = [0u8; 12];
                    p.copy_from_slice(&self.buf);
                    self.buf.clear();
                    self.xfer = Xfer::Idle;
                    self.packet(p);
                }
            }
            Xfer::BufferOut => {
                self.buf.push(v);
                if self.buf.len() >= SECTOR {
                    self.sector_buffer = std::mem::take(&mut self.buf);
                    self.xfer = Xfer::Idle;
                    self.pos = 0;
                    self.done();
                }
            }
            Xfer::PioOut { lba, block } => {
                self.buf.push(v);
                if self.buf.len().is_multiple_of(block) || self.buf.len() >= self.pos {
                    // A block (or the whole transfer) arrived.
                    if self.buf.len() >= self.pos {
                        let data = std::mem::take(&mut self.buf);
                        self.xfer = Xfer::Idle;
                        self.pos = 0;
                        self.write_sectors(lba, &data);
                    } else {
                        *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
                        self.irq = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// Store `data` at sector `lba` and finish the command.
    fn write_sectors(&mut self, lba: u64, data: &[u8]) {
        let ok = self.drive().is_some_and(|d| {
            let Some(at) = lba.checked_mul(SECTOR as u64) else {
                return false;
            };
            let stored = match (&mut d.sparse.0, &mut d.image) {
                (Some(s), _) => s.write_at(at, data).is_ok(),
                (None, Some(i)) => {
                    let span = usize::try_from(at)
                        .ok()
                        .and_then(|at| i.get_mut(at..at.checked_add(data.len())?));
                    match span {
                        Some(span) => {
                            span.copy_from_slice(data);
                            true
                        }
                        None => false,
                    }
                }
                (None, None) => false,
            };
            if stored {
                d.dirty = true;
                d.blocks_written += (data.len() / SECTOR) as u64;
            }
            stored
        });
        if ok {
            let unit = self.unit() as u8;
            if self.write_log.len() >= 256 {
                self.write_log.pop_front();
            }
            self.write_log
                .push_back((unit, lba, (data.len() / SECTOR) as u32));
            if self.verify_writes {
                let back = self
                    .drive()
                    .and_then(|d| d.read_blocks(lba, SECTOR, data.len()));
                if back.as_deref() != Some(data) {
                    self.write_mismatches += 1;
                    let cmd = self.log.last().map_or(0, |e| e.1);
                    self.note_error(cmd, 0xFF, 0);
                }
            }
            *self.st_mut() = st::DRDY | st::DSC;
            self.irq = true;
        } else {
            self.abort();
        }
    }

    // ---- commands --------------------------------------------------------------

    fn is_atapi(&self) -> bool {
        self.drives[self.unit()]
            .as_ref()
            .is_some_and(|d| d.kind == Kind::CdRom)
    }

    /// Note an error for the diagnostics.
    fn note_error(&mut self, op: u8, key: u8, asc: u8) {
        if self.errors.len() >= 64 {
            self.errors.pop_front();
        }
        self.errors.push_back((self.unit() as u8, op, key, asc));
        self.error_count += 1;
    }

    fn abort(&mut self) {
        let cmd = self.log.last().map_or(0, |e| e.1);
        self.note_error(cmd, 0, 0);
        self.xfer = Xfer::Idle;
        self.buf.clear();
        self.pos = 0;
        self.error = ABRT;
        *self.st_mut() = st::DRDY | st::DSC | st::ERR;
        self.irq = true;
    }

    fn done(&mut self) {
        self.error = 0;
        *self.st_mut() = st::DRDY | st::DSC;
        self.irq = true;
    }

    /// The LBA and sector count of a read/write command (`ext` = 48-bit).
    fn lba_count(&self, ext: bool) -> (u64, usize) {
        if ext {
            let lba = u64::from(self.lba[0])
                | u64::from(self.lba[1]) << 8
                | u64::from(self.lba[2]) << 16
                | u64::from(self.hob[1]) << 24
                | u64::from(self.hob[2]) << 32
                | u64::from(self.hob[3]) << 40;
            let n = usize::from(self.hob[0]) << 8 | usize::from(self.count);
            (lba, if n == 0 { 65536 } else { n })
        } else {
            let lba = if self.device & 0x40 != 0 {
                u64::from(self.lba[0])
                    | u64::from(self.lba[1]) << 8
                    | u64::from(self.lba[2]) << 16
                    | u64::from(self.device & 0x0F) << 24
            } else {
                // CHS with the geometry IDENTIFY reports (16 heads, 63 sectors).
                let cyl = u64::from(self.lba[1]) | u64::from(self.lba[2]) << 8;
                let head = u64::from(self.device & 0x0F);
                (cyl * 16 + head) * 63 + u64::from(self.lba[0]).saturating_sub(1)
            };
            let n = usize::from(self.count);
            (lba, if n == 0 { 256 } else { n })
        }
    }

    /// Sectors `lba..lba+n` of the selected disk.
    fn read_sectors(&mut self, lba: u64, n: usize) -> Option<Vec<u8>> {
        let d = self.drive()?;
        let data = d.read_blocks(lba, SECTOR, n.checked_mul(SECTOR)?)?;
        d.blocks_read += n as u64;
        Some(data)
    }

    fn command(&mut self, cmd: u8) {
        let unit = self.unit() as u8;
        if self.log.len() >= 64 {
            self.log.remove(0);
        }
        self.log.push((unit, cmd));
        if self.first[usize::from(unit & 1)].len() < 64 {
            self.first[usize::from(unit & 1)].push(cmd);
        }
        let Some(kind) = self.drives[self.unit()].as_ref().map(|d| d.kind) else {
            return;
        };
        self.irq = false;
        self.error = 0;
        self.dma_finished = false;
        self.plain_pio = false;
        if kind == Kind::CdRom {
            return self.atapi_command(cmd);
        }
        let multiple = self.drives[self.unit()]
            .as_ref()
            .map_or(1, |d| usize::from(d.multiple.max(1)));
        match cmd {
            // IDENTIFY DEVICE
            0xEC => {
                let data = self.identify_data();
                self.start_pio_in(data, SECTOR);
            }
            // READ SECTORS, READ SECTORS EXT, READ MULTIPLE (EXT)
            0x20 | 0x21 | 0x24 | 0xC4 | 0x29 => {
                let ext = matches!(cmd, 0x24 | 0x29);
                let (lba, n) = self.lba_count(ext);
                let block = if matches!(cmd, 0xC4 | 0x29) {
                    multiple * SECTOR
                } else {
                    SECTOR
                };
                match self.read_sectors(lba, n) {
                    Some(data) => self.start_pio_in(data, block),
                    None => self.abort(),
                }
            }
            // WRITE SECTORS, WRITE SECTORS EXT, WRITE MULTIPLE (EXT)
            0x30 | 0x31 | 0x34 | 0xC5 | 0x39 => {
                let ext = matches!(cmd, 0x34 | 0x39);
                let (lba, n) = self.lba_count(ext);
                if lba + n as u64 > self.drive().map_or(0, |d| d.blocks()) {
                    return self.abort();
                }
                let block = if matches!(cmd, 0xC5 | 0x39) {
                    multiple * SECTOR
                } else {
                    SECTOR
                };
                self.buf.clear();
                self.pos = n * SECTOR; // the bytes expected
                self.xfer = Xfer::PioOut { lba, block };
                *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
            }
            // READ DMA, READ DMA EXT
            0xC8 | 0xC9 | 0x25 => {
                let (lba, n) = self.lba_count(cmd == 0x25);
                match self.read_sectors(lba, n) {
                    Some(data) => {
                        self.buf = data;
                        self.pos = 0;
                        self.xfer = Xfer::DmaIn;
                        *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
                    }
                    None => self.abort(),
                }
            }
            // WRITE DMA, WRITE DMA EXT
            0xCA | 0xCB | 0x35 => {
                let (lba, n) = self.lba_count(cmd == 0x35);
                if lba + n as u64 > self.drive().map_or(0, |d| d.blocks()) {
                    return self.abort();
                }
                self.buf.clear();
                self.pos = n * SECTOR;
                self.xfer = Xfer::DmaOut { lba };
                *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
            }
            // WRITE BUFFER / READ BUFFER: one sector to and from the drive's
            // buffer (Drive Setup and the LC 580's ROM test the data path
            // with them).
            0xE8 => {
                self.buf.clear();
                self.pos = SECTOR;
                self.xfer = Xfer::BufferOut;
                *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
            }
            0xE4 => {
                let mut data = self.sector_buffer.clone();
                data.resize(SECTOR, 0);
                self.start_pio_in(data, SECTOR);
            }
            // READ VERIFY SECTORS (EXT)
            0x40..=0x42 => {
                let (lba, n) = self.lba_count(cmd == 0x42);
                if lba + n as u64 > self.drive().map_or(0, |d| d.blocks()) {
                    self.abort();
                } else {
                    self.done();
                }
            }
            // SET FEATURES: the transfer mode (sub-command 3) is noted.
            0xEF => {
                if self.feature == 3 && self.count & 0xF8 == 0x20 {
                    let mode = self.count & 7;
                    if let Some(d) = self.drive() {
                        d.dma_mode = mode;
                    }
                }
                self.done();
            }
            // SET MULTIPLE MODE
            0xC6 => {
                let n = self.count;
                if n > 16 || (n != 0 && !n.is_power_of_two()) {
                    return self.abort();
                }
                if let Some(d) = self.drive() {
                    d.multiple = n;
                }
                self.done();
            }
            // CHECK POWER MODE: active.
            0xE5 | 0x98 => {
                self.count = 0xFF;
                self.done();
            }
            // INITIALIZE DEVICE PARAMETERS, RECALIBRATE, SEEK, FLUSH CACHE
            // (EXT), IDLE (IMMEDIATE), STANDBY (IMMEDIATE), SLEEP, NOP-like.
            0x91
            | 0x10..=0x1F
            | 0x70..=0x7F
            | 0xE7
            | 0xEA
            | 0xE0..=0xE3
            | 0xE6
            | 0x94..=0x97
            | 0x99 => self.done(),
            // EXECUTE DEVICE DIAGNOSTIC: both drives take it.
            0x90 => {
                self.signature();
                self.error = 1;
                self.other = Some(TaskFile::signature(self.drives[self.unit() ^ 1].as_ref()));
                self.irq = true;
            }
            // IDENTIFY PACKET DEVICE, PACKET, DEVICE RESET: not an ATAPI drive.
            _ => self.abort(),
        }
    }

    fn start_pio_in(&mut self, data: Vec<u8>, block: usize) {
        self.buf = data;
        self.pos = 0;
        self.xfer = Xfer::PioIn { block };
        *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
        self.irq = true;
    }

    // ---- ATAPI -------------------------------------------------------------------

    fn atapi_command(&mut self, cmd: u8) {
        match cmd {
            // DEVICE RESET
            0x08 => {
                self.xfer = Xfer::Idle;
                self.buf.clear();
                self.signature();
                self.error = 1;
            }
            // IDENTIFY PACKET DEVICE
            0xA1 => {
                let data = self.identify_data();
                self.buf = data;
                self.pos = 0;
                // Not an ATAPI data phase: plain PIO, no completion interrupt.
                self.xfer = Xfer::PioIn { block: SECTOR };
                *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
                self.irq = true;
                self.plain_pio = true;
            }
            // PACKET: the host sends 12 command bytes next.
            0xA0 => {
                self.packet_dma = self.feature & 1 != 0;
                let limit = usize::from(self.lba[1]) | usize::from(self.lba[2]) << 8;
                self.byte_limit = match limit {
                    0 => 0xFFFE,
                    n => n & !1,
                }
                .max(2);
                self.buf.clear();
                self.xfer = Xfer::Packet;
                self.count = 1; // a command packet is expected
                *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
            }
            // SET FEATURES, idle/standby/sleep, CHECK POWER MODE, NOP
            0xEF | 0xE0..=0xE3 | 0xE6 => self.done(),
            0xE5 => {
                self.count = 0xFF;
                self.done();
            }
            // IDENTIFY DEVICE and everything else: aborted, with the ATAPI
            // signature in the task file.
            _ => {
                self.signature();
                self.abort();
            }
        }
    }

    /// Finish an ATAPI command without data: good status, or a check
    /// condition with the sense key in the error register.
    fn packet_end(&mut self, sense: (u8, u8, u8)) {
        if let Some(d) = self.drive() {
            d.sense = sense;
        }
        self.xfer = Xfer::Idle;
        self.buf.clear();
        self.pos = 0;
        self.count = 3; // status: command complete
        if sense.0 == 0 {
            self.error = 0;
            *self.st_mut() = st::DRDY | st::DSC;
        } else {
            let op = self.packets.last().map_or(0, |p| p[0]);
            self.note_error(op, sense.0, sense.1);
            self.error = sense.0 << 4 | ABRT;
            *self.st_mut() = st::DRDY | st::DSC | st::ERR;
        }
        self.irq = true;
    }

    /// Send `data` (at most `alloc` bytes) to the host as the data-in phase
    /// of the packet.
    fn packet_data(&mut self, mut data: Vec<u8>, alloc: usize) {
        data.truncate(alloc);
        if let Some(d) = self.drive() {
            d.sense = (0, 0, 0);
        }
        if data.is_empty() {
            return self.packet_end((0, 0, 0));
        }
        self.buf = data;
        self.pos = 0;
        self.error = 0;
        if self.packet_dma {
            self.xfer = Xfer::DmaIn;
            self.count = 2;
            *self.st_mut() = st::DRDY | st::DSC | st::DRQ;
        } else {
            let block = self.byte_limit;
            self.xfer = Xfer::PioIn { block };
            self.next_pio_block(block);
        }
    }

    fn packet(&mut self, p: [u8; 12]) {
        if self.packets.len() >= 4096 {
            self.packets.drain(..2048);
        }
        self.packets.push(p);
        let be16 = |i: usize| usize::from(p[i]) << 8 | usize::from(p[i + 1]);
        let be32 = |i: usize| {
            u64::from(p[i]) << 24
                | u64::from(p[i + 1]) << 16
                | u64::from(p[i + 2]) << 8
                | u64::from(p[i + 3])
        };
        let Some((blocks, present, attention, locked, sense, dvd)) = self.drive().map(|d| {
            (
                d.blocks(),
                d.present(),
                d.attention,
                d.locked,
                d.sense,
                d.is_dvd(),
            )
        }) else {
            return;
        };
        const NOT_READY: (u8, u8, u8) = (2, 0x3A, 0);
        const ILLEGAL: (u8, u8, u8) = (5, 0x20, 0);
        const BAD_FIELD: (u8, u8, u8) = (5, 0x24, 0);
        const OUT_OF_RANGE: (u8, u8, u8) = (5, 0x21, 0);
        // A new disc is reported once (not to INQUIRY and REQUEST SENSE).
        if attention && !matches!(p[0], 0x12 | 0x03) {
            if let Some(d) = self.drive() {
                d.attention = false;
            }
            return self.packet_end((6, 0x28, 0));
        }
        // The audio commands (and READ TOC of a disc with audio tracks).
        if present {
            if let Some(reply) = self.drive().and_then(|d| d.audio.command(&p)) {
                use crate::cd_audio::Reply;
                return match reply {
                    Reply::Data(d) => {
                        let n = d.len();
                        self.packet_data(d, n)
                    }
                    Reply::Done => self.packet_end((0, 0, 0)),
                    Reply::Check(s) => self.packet_end(s),
                };
            }
        }
        match p[0] {
            // TEST UNIT READY
            0x00 => self.packet_end(if present { (0, 0, 0) } else { NOT_READY }),
            // REQUEST SENSE
            0x03 => {
                let (key, asc, ascq) = sense;
                let mut s = vec![0u8; 18];
                s[0] = 0x70;
                s[2] = key;
                s[7] = 10;
                s[12] = asc;
                s[13] = ascq;
                self.packet_data(s, usize::from(p[4]));
            }
            // INQUIRY
            0x12 => {
                let mut s = vec![0u8; 36];
                s[0] = 5; // CD-ROM
                s[1] = 0x80; // removable
                s[3] = 0x21; // ATAPI, response format 1
                s[4] = 31;
                s[8..16].copy_from_slice(b"MACCLSC ");
                s[16..32].copy_from_slice(if dvd {
                    b"DVD-ROM DRIVE   "
                } else {
                    b"CD-ROM DRIVE    "
                });
                s[32..36].copy_from_slice(b"1.0 ");
                self.packet_data(s, usize::from(p[4]));
            }
            // START STOP UNIT: LoEj with start clear ejects.
            0x1B => {
                if p[4] & 3 == 2 {
                    if locked {
                        return self.packet_end((5, 0x53, 2));
                    }
                    if let Some(d) = self.drive() {
                        d.image = None;
                        d.sparse = Backing(None);
                        d.audio.set_disc(None);
                    }
                } else if p[4] & 1 == 0 {
                    // A stop ends a play.
                    if let Some(d) = self.drive() {
                        d.audio.stop();
                    }
                }
                self.packet_end((0, 0, 0));
            }
            // PREVENT ALLOW MEDIUM REMOVAL
            0x1E => {
                if let Some(d) = self.drive() {
                    d.locked = p[4] & 1 != 0;
                }
                self.packet_end((0, 0, 0));
            }
            // READ CAPACITY (10)
            0x25 => {
                if !present {
                    return self.packet_end(NOT_READY);
                }
                let mut s = Vec::new();
                s.extend_from_slice(&(blocks.saturating_sub(1) as u32).to_be_bytes());
                s.extend_from_slice(&(CD_BLOCK as u32).to_be_bytes());
                self.packet_data(s, 8);
            }
            // READ (10), READ (12), and READ CD for the user data of a data
            // track (flag byte 9 = `$10`; the Mac OS ROM's CD driver reads
            // this way). Other READ CD fields (sync, headers, EDC, subcode)
            // are not provided.
            0x28 | 0xA8 | 0xBE => {
                if !present {
                    return self.packet_end(NOT_READY);
                }
                if p[0] == 0xBE && (p[9] & 0xF8 != 0x10 || p[10] & 7 != 0) {
                    return self.packet_end(BAD_FIELD);
                }
                let lba = be32(2);
                let n = match p[0] {
                    0x28 => be16(7) as u64,
                    0xBE => be32(5) & 0x00FF_FFFF,
                    _ => be32(6),
                };
                if lba + n > blocks {
                    return self.packet_end(OUT_OF_RANGE);
                }
                if n == 0 {
                    return self.packet_end((0, 0, 0));
                }
                // (The length is at most the count field's 16 MB blocks of
                // a READ (12); a host asks for far less at a time.)
                let Some(len) = usize::try_from(n)
                    .ok()
                    .and_then(|n| n.checked_mul(CD_BLOCK))
                else {
                    return self.packet_end(BAD_FIELD);
                };
                let data = self.drive().and_then(|d| {
                    let data = d.read_blocks(lba, CD_BLOCK, len)?;
                    d.blocks_read += n;
                    Some(data)
                });
                match data {
                    Some(data) => self.packet_data(data, len),
                    None => self.packet_end(NOT_READY),
                }
            }
            // SEEK (10), SET CD SPEED
            0x2B | 0xBB => self.packet_end(if present { (0, 0, 0) } else { NOT_READY }),
            // READ TOC: one data track and the lead-out.
            0x43 => {
                if !present {
                    return self.packet_end(NOT_READY);
                }
                let msf = p[1] & 2 != 0;
                let format = (p[2] & 0x0F).max(p[9] >> 6);
                let addr = |lba: u64| -> [u8; 4] {
                    if msf {
                        let [m, s, f] = msf_of(lba);
                        [0, m, s, f]
                    } else {
                        (lba as u32).to_be_bytes()
                    }
                };
                let mut s = vec![0, 0, 1, 1];
                match format {
                    0 => {
                        if p[6] <= 1 {
                            s.extend_from_slice(&[0, 0x14, 1, 0]);
                            s.extend_from_slice(&addr(0));
                        }
                        s.extend_from_slice(&[0, 0x14, 0xAA, 0]);
                        s.extend_from_slice(&addr(blocks));
                    }
                    1 => {
                        // Session information: the first track of the last session.
                        s.extend_from_slice(&[0, 0x14, 1, 0]);
                        s.extend_from_slice(&addr(0));
                    }
                    2 => {
                        // Full TOC of the one session: points A0 (first
                        // track), A1 (last track), A2 (lead-out) and track 1,
                        // 11 bytes each with the position as minute, second,
                        // frame in the last three.
                        let f = msf_of;
                        for (point, pos) in [
                            (0xA0, [1, 0, 0]),
                            (0xA1, [1, 0, 0]),
                            (0xA2, f(blocks)),
                            (0x01, f(0)),
                        ] {
                            s.extend_from_slice(&[1, 0x14, 0, point, 0, 0, 0, 0]);
                            s.extend_from_slice(&pos);
                        }
                    }
                    _ => return self.packet_end(BAD_FIELD),
                }
                let n = s.len() - 2;
                s[0] = (n >> 8) as u8;
                s[1] = n as u8;
                self.packet_data(s, be16(7));
            }
            // MODE SENSE (6) and (10)
            0x1A | 0x5A => {
                let page = p[2] & 0x3F;
                let mut pages = Vec::new();
                if matches!(page, 0x01 | 0x3F) {
                    // Read error recovery.
                    pages.extend_from_slice(&[0x01, 6, 0, 3, 0, 0, 0, 0]);
                }
                if matches!(page, 0x0E | 0x3F) {
                    // CD audio control.
                    let page = self
                        .drive()
                        .map(|d| d.audio.audio_page())
                        .unwrap_or_default();
                    pages.extend_from_slice(&page);
                }
                if matches!(page, 0x2A | 0x3F) {
                    // Capabilities: reads CD-R, a tray that locks and ejects,
                    // 4x speed (706 kB/s).
                    // (Byte 2 bit 3: reads DVD-ROM, with a DVD in the drive.)
                    let media = if dvd { 0x0B } else { 0x03 };
                    let mut c = vec![0x2A, 18, media, 0, 0x71, 0x60, 0x29, 0];
                    c.extend_from_slice(&706u16.to_be_bytes());
                    c.extend_from_slice(&[0, 2, 0, 128]);
                    c.extend_from_slice(&706u16.to_be_bytes());
                    c.extend_from_slice(&[0, 0, 0, 0]);
                    pages.extend(c);
                }
                if pages.is_empty() {
                    return self.packet_end(BAD_FIELD);
                }
                let medium = if present { 0x01 } else { 0x70 };
                let (mut s, alloc) = if p[0] == 0x1A {
                    (
                        vec![(3 + pages.len()) as u8, medium, 0, 0],
                        usize::from(p[4]),
                    )
                } else {
                    let n = 6 + pages.len();
                    (
                        vec![(n >> 8) as u8, n as u8, medium, 0, 0, 0, 0, 0],
                        be16(7),
                    )
                };
                s.extend(pages);
                self.packet_data(s, alloc);
            }
            // GET CONFIGURATION (a DVD-ROM drive's; the CD-ROM drive does
            // not know the command, as before).
            0x46 if dvd => {
                let s = configuration(p[1] & 3, be16(2) as u16, present);
                self.packet_data(s, be16(7));
            }
            // READ DVD STRUCTURE
            0xAD if dvd => {
                if !present {
                    return self.packet_end(NOT_READY);
                }
                match dvd_structure(p[7], p[6], blocks) {
                    Some(s) => self.packet_data(s, be16(8)),
                    None => self.packet_end(BAD_FIELD),
                }
            }
            _ => self.packet_end(ILLEGAL),
        }
    }
}

/// A block address as minutes, seconds and frames (75 a second, 150
/// frames of lead-in). A DVD's blocks go past what the form can hold:
/// those read 255:59:74, as drives report them.
fn msf_of(lba: u64) -> [u8; 3] {
    let f = lba + 150;
    if f / 75 / 60 > 255 {
        return [255, 59, 74];
    }
    [(f / 75 / 60) as u8, (f / 75 % 60) as u8, (f % 75) as u8]
}

/// The answer to GET CONFIGURATION for a DVD-ROM drive (MMC): the header
/// (data length, current profile) and the feature descriptors from
/// `start` on. `rt` 0 asks for all features, 1 for the current ones, 2
/// for the one named. The profiles are DVD-ROM (`0x0010`, current with a
/// disc in) and CD-ROM (`0x0008`).
fn configuration(rt: u8, start: u16, present: bool) -> Vec<u8> {
    let cur = u8::from(present);
    // (code, version/persistent/current byte, data)
    let features: [(u16, u8, Vec<u8>); 7] = [
        // Profile list.
        (0x0000, 0x03, vec![0x00, 0x10, cur, 0, 0x00, 0x08, 0, 0]),
        // Core: the physical interface is ATAPI.
        (0x0001, 0x03, vec![0, 0, 0, 2]),
        // Morphing.
        (0x0002, 0x03, vec![0, 0, 0, 0]),
        // Removable medium: a tray that ejects and locks.
        (0x0003, 0x03, vec![0x29, 0, 0, 0]),
        // Random readable: 2048-byte blocks, one at a time.
        (0x0010, cur, vec![0, 0, 8, 0, 0, 1, 0, 0]),
        // CD read.
        (0x001E, 0x08, vec![0, 0, 0, 0]),
        // DVD read.
        (0x001F, cur, vec![]),
    ];
    let mut s = vec![0, 0, 0, 0, 0, 0, 0, if present { 0x10 } else { 0 }];
    for (code, flags, data) in features {
        let wanted = match rt {
            2 => code == start,
            1 => code >= start && flags & 1 != 0,
            _ => code >= start,
        };
        if wanted {
            s.extend_from_slice(&code.to_be_bytes());
            s.push(flags);
            s.push(data.len() as u8);
            s.extend(data);
        }
    }
    let n = (s.len() - 4) as u32;
    s[0..4].copy_from_slice(&n.to_be_bytes());
    s
}

/// The answer to READ DVD STRUCTURE for a pressed DVD-ROM of `blocks`
/// blocks: format 0 (physical format information of `layer`), 1
/// (copyright information: no protection, every region) and 4
/// (manufacturing information, blank). `None` for another format or a
/// layer the disc does not have.
fn dvd_structure(format: u8, layer: u8, blocks: u64) -> Option<Vec<u8>> {
    let two_layers = blocks > DVD_LAYER_BLOCKS;
    let body = match format {
        0x00 => {
            if layer > u8::from(two_layers) {
                return None;
            }
            let mut b = vec![0u8; 2048];
            // DVD-ROM, version 1; a 120 mm disc, 10.08 Mbit/s.
            b[0] = 0x01;
            b[1] = 0x02;
            // The layers (parallel track path), embossed data.
            b[2] = u8::from(two_layers) << 5 | 0x01;
            // 0.267 um a bit, 0.74 um a track.
            b[3] = 0x00;
            let end = DVD_DATA_START + blocks - 1;
            b[5..8].copy_from_slice(&DVD_DATA_START.to_be_bytes()[5..8]);
            b[9..12].copy_from_slice(&end.to_be_bytes()[5..8]);
            if two_layers {
                let end0 = DVD_DATA_START + DVD_LAYER_BLOCKS - 1;
                b[13..16].copy_from_slice(&end0.to_be_bytes()[5..8]);
            }
            b
        }
        0x01 => vec![0, 0, 0, 0],
        0x04 => vec![0u8; 2048],
        _ => return None,
    };
    let mut s = ((body.len() + 2) as u16).to_be_bytes().to_vec();
    s.extend_from_slice(&[0, 0]);
    s.extend(body);
    Some(s)
}

impl DmaDevice for AtaChannel {
    fn dma_read(&mut self, buf: &mut [u8]) -> usize {
        if self.xfer != Xfer::DmaIn {
            return 0;
        }
        let n = buf.len().min(self.buf.len() - self.pos);
        buf[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        if self.pos >= self.buf.len() {
            // Everything went out: the command completes.
            self.xfer = Xfer::Idle;
            self.buf.clear();
            self.pos = 0;
            *self.st_mut() = st::DRDY | st::DSC;
            if self.is_atapi() {
                self.count = 3;
            }
            self.irq = true;
            self.dma_finished = true;
        }
        n
    }

    fn dma_write(&mut self, buf: &[u8]) -> usize {
        let Xfer::DmaOut { lba } = self.xfer else {
            return 0;
        };
        let n = buf.len().min(self.pos - self.buf.len());
        self.buf.extend_from_slice(&buf[..n]);
        if self.buf.len() >= self.pos {
            let data = std::mem::take(&mut self.buf);
            self.xfer = Xfer::Idle;
            self.pos = 0;
            self.write_sectors(lba, &data);
            self.dma_finished = true;
        }
        n
    }

    fn dma_start(&mut self) {
        self.dma_finished = false;
    }

    fn dma_done(&self) -> bool {
        // A channel started before the drive's command waits for it.
        self.dma_finished
    }
}

/// A drive that is still working on its command, as its DBDMA channel
/// sees it: nothing to give or take yet (the G3's and the G4's cells).
pub struct BusyDrive<'a>(pub &'a mut AtaChannel);

impl DmaDevice for BusyDrive<'_> {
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

#[cfg(test)]
mod tests;
