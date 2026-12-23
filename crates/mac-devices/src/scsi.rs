//! NCR 5380 SCSI controller with direct-access targets
//! (a hard disk backed by an image).
//!
//! The model follows the register-level protocol the Macintosh SCSI Manager
//! uses: arbitration, selection (SEL + target ID on the data bus), then the
//! target drives the bus phases (command, data in/out, status, message in)
//! with REQ/ACK handshakes. Data phases may use "pseudo-DMA": with MR bit 1
//! set the CPU polls BSR.DRQ and reads/writes the DACK port (address bit 9).

use mac_core::sparse::DiskStore;

/// Block size of the emulated disk.
pub const BLOCK: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Phase {
    Free,
    /// Selected; waiting for the initiator to release SEL.
    Selected,
    Command,
    DataIn,
    DataOut,
    Status,
    MsgIn,
}

impl Phase {
    /// (I/O, C/D, MSG) bus signals driven by the target in this phase.
    fn bits(self) -> u8 {
        match self {
            Phase::DataIn => 0b001,
            Phase::DataOut => 0b000,
            Phase::Command => 0b010,
            Phase::Status => 0b011,
            Phase::MsgIn => 0b111,
            Phase::Free | Phase::Selected => 0,
        }
    }
}

/// What a data-out phase is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Out {
    /// WRITE: first block.
    Blocks(usize),
    /// WRITE to a CD-ROM whose drive is set to swallow writes.
    Discard,
    /// MODE SELECT parameter list.
    ModeSelect,
    /// FORMAT UNIT defect list header (4 bytes).
    FormatHeader,
    /// FORMAT UNIT defect list body.
    FormatList,
    /// VERIFY with byte compare: first block.
    Verify(usize),
}

/// Sense data: (key, additional sense code, qualifier).
type Sense = (u8, u8, u8);

const NO_SENSE: Sense = (0, 0, 0);
const ILLEGAL_REQUEST: u8 = 5;
const MISCOMPARE: u8 = 0xE;
/// Invalid command operation code.
const INVALID_OPCODE: Sense = (ILLEGAL_REQUEST, 0x20, 0);
/// Logical block address out of range.
const LBA_RANGE: Sense = (ILLEGAL_REQUEST, 0x21, 0);
/// Invalid field in CDB.
const INVALID_CDB: Sense = (ILLEGAL_REQUEST, 0x24, 0);
/// Invalid field in parameter list.
const INVALID_PARAMS: Sense = (ILLEGAL_REQUEST, 0x26, 0);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Target {
    id: u8,
    image: DiskStore,
    /// Sense data of the last CHECK CONDITION, cleared by REQUEST SENSE.
    sense: Sense,
    /// Mode pages set by MODE SELECT (page code, bytes after the 2-byte
    /// page header).
    pages: Vec<(u8, Vec<u8>)>,
    /// FORMAT UNIT commands completed on this target.
    formats: u32,
    /// Set for a CD-ROM target (read-only, removable, selectable block size).
    #[serde(default)]
    cd: Option<CdState>,
}

/// The state of a CD-ROM target.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct CdState {
    /// Logical block size the host reads in (512 like a disk, or 2048).
    block: usize,
    /// A disc is in the drive.
    medium: bool,
    /// PREVENT MEDIUM REMOVAL is in force.
    prevent: bool,
    /// The audio player (a disc with audio tracks plays through it).
    #[serde(default)]
    audio: crate::cd_audio::CdPlayer,
}

const NOT_READY: u8 = 2;
const UNIT_ATTENTION: u8 = 6;
/// A unit attention that has not been reported yet (kept in the sense key of
/// the target; the bit never reaches the host). The next command other than
/// INQUIRY and REQUEST SENSE answers CHECK CONDITION once and leaves the
/// plain sense data for a REQUEST SENSE; the command after that runs.
const UA_PENDING: u8 = 0x80 | UNIT_ATTENTION;
/// Most entries kept in [`Ncr5380::commands`]: when it is full the older
/// half goes (a guest CD-ROM driver polls its drive every two seconds for
/// as long as the Mac runs, and the log is part of saved states).
pub const COMMAND_LOG: usize = 16_384;
const DATA_PROTECT: u8 = 7;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Ncr5380 {
    odr: u8,
    icr: u8,
    mode: u8,
    tcr: u8,
    ser: u8,
    dma_active: bool,
    prev_ack: bool,

    targets: Vec<Target>,
    /// Index into `targets` of the selected target.
    cur: usize,
    phase: Phase,
    req: bool,
    cdb: Vec<u8>,
    data: Vec<u8>,
    pos: usize,
    /// Data-out in progress: (purpose, expected bytes).
    write: Option<(Out, usize)>,
    status: u8,
    /// The command descriptor blocks received, the last [`COMMAND_LOG`] at
    /// most (diagnostics/tests).
    pub commands: Vec<Vec<u8>>,
    /// SCSI IDs of the targets selected, each with the index its command
    /// has (or will have) in `commands`; entries go with the commands they
    /// point at (diagnostics/tests).
    pub selections: Vec<(u8, usize)>,
    /// 512-byte blocks read and written by the host so far (activity display).
    pub blocks_read: u64,
    pub blocks_written: u64,
    /// Accept writes to CD-ROM targets and throw the data away (GOOD status)
    /// instead of refusing them with DATA PROTECT. A guest that mounts an
    /// Apple-partitioned disc through its ordinary disk driver writes to it
    /// (Desktop files) and loops forever on the refusal.
    #[serde(default)]
    pub cd_swallow_writes: bool,
    /// The vendor (8 bytes) and product (16 bytes) a hard disk gives in its
    /// INQUIRY data; `None`: [`DISK_IDENTITY`].
    #[serde(default)]
    pub disk_identity: Option<([u8; 8], [u8; 16])>,
    /// Commands run through `host_begin` as (ID, CDB, status), the first 400
    /// (diagnostics).
    #[serde(skip)]
    pub host_log: Vec<(u8, Vec<u8>, u8)>,
    /// Bit n: a CD-ROM driver in the guest uses the drive at ID n. It has
    /// sent a command only such a driver sends, not the ROM or the hard disk
    /// driver from a disc: MODE SENSE for Apple's signature page, TEST UNIT
    /// READY or PREVENT/ALLOW MEDIUM REMOVAL. Not saved; see
    /// [`Ncr5380::cd_driver_seen`].
    #[serde(skip)]
    cd_driver: u8,
    /// CHECK CONDITIONs answered: (target ID, operation code, sense key,
    /// additional sense code), the last [`CHECK_LOG`] (diagnostics: the
    /// desktop's console shows new ones).
    #[serde(skip)]
    pub check_log: std::collections::VecDeque<(u8, u8, u8, u8)>,
    /// CHECK CONDITIONs answered in all.
    #[serde(skip)]
    pub checks: u64,
    /// A DMA send's last byte has gone onto the bus: the chip asks for
    /// another (DRQ) until DMA mode is turned off. The Plus's ROM waits
    /// for this DRQ after a blind write to know the last byte was taken.
    #[serde(default)]
    send_done: bool,
}

/// The hard disks' INQUIRY vendor and product unless a bus sets its own
/// ([`Ncr5380::disk_identity`]): Apple's tools on the 68k Macs take them.
pub const DISK_IDENTITY: ([u8; 8], [u8; 16]) = (*b"APPLE   ", *b"EMULATED DISK   ");

/// A drive Drive Setup (Mac OS 8 and 9) lists and initializes: its `fSCR`
/// resources name the drives it supports by vendor and product
/// (`QUANTUM,FIREBALL*` among them), and it shows any other SCSI disk as
/// "<not supported>".
pub const QUANTUM_FIREBALL: ([u8; 8], [u8; 16]) = (*b"QUANTUM ", *b"FIREBALL1080S   ");

/// Entries kept in [`Ncr5380::check_log`].
pub const CHECK_LOG: usize = 64;

impl Default for Ncr5380 {
    fn default() -> Self {
        Ncr5380 {
            odr: 0,
            icr: 0,
            mode: 0,
            tcr: 0,
            ser: 0,
            dma_active: false,
            prev_ack: false,
            targets: Vec::new(),
            cur: 0,
            phase: Phase::Free,
            req: false,
            cdb: Vec::new(),
            data: Vec::new(),
            pos: 0,
            write: None,
            status: 0,
            commands: Vec::new(),
            selections: Vec::new(),
            blocks_read: 0,
            blocks_written: 0,
            host_log: Vec::new(),
            cd_driver: 0,
            cd_swallow_writes: false,
            disk_identity: None,
            check_log: std::collections::VecDeque::new(),
            checks: 0,
            send_done: false,
        }
    }
}

/// What follows the command bytes of a command run through
/// [`Ncr5380::host_begin`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostXfer {
    /// The target sends this data to the initiator.
    In(Vec<u8>),
    /// The target wants this many bytes from the initiator.
    Out(usize),
    /// Straight to the status phase.
    None,
}

fn cdb_len(op: u8) -> usize {
    match op >> 5 {
        0 => 6,
        1 | 2 => 10,
        5 => 12,
        _ => 6,
    }
}

/// The logical block size a CD-ROM drive starts with for this disc: the one
/// its Apple driver descriptor map (block 0, `ER`) is written for. The Mac
/// ROM reads the disc's driver with block numbers and counts in that unit
/// without asking the drive (a Mac OS install CD says 2048, an HFS volume
/// wrapped with the hard disk driver 512); a disc without a map gets 512,
/// and a map in 512-byte blocks that lists no driver (as Toast writes for
/// an HFS disc) 2048, which Apple's CD-ROM driver reads in without
/// selecting it (it looks for the map in block 0 and for an ISO 9660
/// descriptor in block 16 of 2048 bytes).
fn cd_block_size(image: &[u8]) -> usize {
    match image.get(..4) {
        Some([b'E', b'R', 0x08, 0x00]) => 2048,
        // A map that lists no driver (a Toast HFS disc): nothing is read
        // from it before Apple's CD-ROM driver, which reads in 2048-byte
        // blocks without selecting them.
        Some([b'E', b'R', ..]) if image.get(16..18) == Some(&[0, 0]) => 2048,
        _ => BLOCK,
    }
}

impl Ncr5380 {
    /// Attach a hard disk image (raw blocks) at SCSI ID `id`.
    pub fn attach_disk(&mut self, id: u8, image: Vec<u8>) {
        let id = id & 7;
        if let Some(t) = self.targets.iter_mut().find(|t| t.id == id) {
            t.image = DiskStore::Mem(image);
            t.cd = None;
        } else {
            self.targets.push(Target {
                id,
                image: DiskStore::Mem(image),
                sense: NO_SENSE,
                pages: Vec::new(),
                formats: 0,
                cd: None,
            });
        }
    }

    /// Put a CD-ROM drive with the disc `image` (an `.iso` or `.toast` file:
    /// raw 2048-byte sectors) at SCSI ID `id`. The drive is read-only and
    /// removable, answers as an Apple CD 300 and, like Apple's drives, reads
    /// in 512-byte blocks until the host selects 2048 with MODE SELECT.
    pub fn attach_cdrom(&mut self, id: u8, mut image: Vec<u8>) {
        let id = id & 7;
        image.resize(image.len().div_ceil(2048) * 2048, 0);
        let mut cd = Some(CdState {
            block: cd_block_size(&image),
            medium: true,
            prevent: false,
            audio: Default::default(),
        });
        if let Some(t) = self.targets.iter_mut().find(|t| t.id == id) {
            // A disc put into a running drive is announced with UNIT ATTENTION;
            // one that is there from power-on is not. The block size is the
            // drive's, not the disc's: it stays what the host last saw or
            // set (a driver reads it once, when it finds the drive).
            if let Some(old) = &t.cd {
                t.sense = (UA_PENDING, 0x28, 0);
                if let Some(c) = cd.as_mut() {
                    c.block = old.block;
                }
            }
            t.image = DiskStore::Mem(image);
            t.cd = cd;
        } else {
            self.targets.push(Target {
                id,
                image: DiskStore::Mem(image),
                sense: NO_SENSE,
                pages: Vec::new(),
                formats: 0,
                cd,
            });
        }
    }

    /// Put a CD-ROM drive without a disc at SCSI ID `id` (a drive that is
    /// empty at power-on: NOT READY, medium not present, until
    /// [`Ncr5380::attach_cdrom`] puts a disc in). It starts with 2048-byte
    /// blocks, a CD-ROM's own sector size.
    pub fn attach_empty_cdrom(&mut self, id: u8) {
        let id = id & 7;
        self.targets.retain(|t| t.id != id);
        self.targets.push(Target {
            id,
            image: DiskStore::Mem(Vec::new()),
            sense: NO_SENSE,
            pages: Vec::new(),
            formats: 0,
            cd: Some(CdState {
                block: 2048,
                medium: false,
                prevent: false,
                audio: Default::default(),
            }),
        });
    }

    /// Take the disc out of the CD-ROM drive at `id` (the eject button).
    /// False when there is no drive or disc, or the host prevented removal.
    pub fn eject_cdrom(&mut self, id: u8) -> bool {
        let Some(t) = self.targets.iter_mut().find(|t| t.id == id & 7) else {
            return false;
        };
        let Some(cd) = t.cd.as_mut() else {
            return false;
        };
        if !cd.medium || cd.prevent {
            return false;
        }
        cd.medium = false;
        cd.audio.set_disc(None);
        t.image = DiskStore::Mem(Vec::new());
        t.sense = (UA_PENDING, 0x28, 0);
        true
    }

    /// The audio of the disc in the CD-ROM drive at `id` (a mixed-mode
    /// disc's, from its cue sheet; `None` for a disc without audio). Call
    /// after [`Ncr5380::attach_cdrom`] puts the disc's data in.
    pub fn set_cd_audio(&mut self, id: u8, disc: Option<mac_core::cdda::AudioDisc>) {
        if let Some(c) = self
            .targets
            .iter_mut()
            .find(|t| t.id == id & 7)
            .and_then(|t| t.cd.as_mut())
        {
            c.audio.set_disc(disc);
        }
    }

    /// The audio players of the CD-ROM drives (for the host to mix what
    /// they play into the sound).
    pub fn cd_players(&mut self) -> impl Iterator<Item = &mut crate::cd_audio::CdPlayer> {
        self.targets
            .iter_mut()
            .filter_map(|t| t.cd.as_mut().map(|c| &mut c.audio))
    }

    /// A CD-ROM driver in the guest uses the drive at `id`: such a driver
    /// polls the drive, so a disc can be changed while the Mac runs. Without
    /// one a disc is only seen at start-up, through the driver on the disc
    /// itself.
    ///
    /// The flag itself is not in saved states (their layout is unchanged),
    /// but it comes back by itself after a load: a locked tray is in the
    /// state and only a CD-ROM driver locks it, and the driver's next poll of
    /// an empty drive (within about two seconds) sets the flag again.
    pub fn cd_driver_seen(&self, id: u8) -> bool {
        self.cd_driver & (1 << (id & 7)) != 0
            || self
                .targets
                .iter()
                .find(|t| t.id == id & 7)
                .and_then(|t| t.cd.as_ref())
                .is_some_and(|c| c.prevent)
    }

    /// A disc is in the CD-ROM drive at `id`.
    pub fn cdrom_present(&self, id: u8) -> bool {
        self.targets
            .iter()
            .find(|t| t.id == id & 7)
            .and_then(|t| t.cd.as_ref())
            .is_some_and(|c| c.medium)
    }

    /// The SCSI target at `id` is a CD-ROM drive (with or without a disc).
    pub fn is_cdrom(&self, id: u8) -> bool {
        self.targets
            .iter()
            .find(|t| t.id == id & 7)
            .is_some_and(|t| t.cd.is_some())
    }

    /// Attach a disk kept in a [`DiskStore`] (in memory or a sparse image file).
    pub fn attach_store(&mut self, id: u8, image: DiskStore) {
        let id = id & 7;
        if let Some(t) = self.targets.iter_mut().find(|t| t.id == id) {
            t.image = image;
            t.cd = None;
        } else {
            self.targets.push(Target {
                id,
                image,
                sense: NO_SENSE,
                pages: Vec::new(),
                formats: 0,
                cd: None,
            });
        }
    }

    /// Move the disk or CD-ROM drive at `id` to another bus's set of
    /// targets, at the same ID (replacing what is there): the Power
    /// Macintosh 8500 keeps one set for each of its SCSI buses. False when
    /// nothing is at `id`.
    pub fn move_target(&mut self, id: u8, to: &mut Ncr5380) -> bool {
        let Some(i) = self.targets.iter().position(|t| t.id == id & 7) else {
            return false;
        };
        let t = self.targets.remove(i);
        to.targets.retain(|o| o.id != t.id);
        to.targets.push(t);
        true
    }

    /// The target at `id` exists (a disk or CD-ROM drive is attached there).
    pub fn has_target(&self, id: u8) -> bool {
        self.targets.iter().any(|t| t.id == id & 7)
    }

    /// Run one whole command against the target at `id` without the bus
    /// handshake (for controllers that sequence the bus themselves, such as
    /// the NCR 53C96): `None` when nothing answers at `id`, else what moves
    /// next. After [`HostXfer::Out`] call [`Ncr5380::host_supply`]; the status
    /// byte is then [`Ncr5380::host_status`].
    pub fn host_begin(&mut self, id: u8, cdb: &[u8]) -> Option<HostXfer> {
        let idx = self.targets.iter().position(|t| t.id == id & 7)?;
        self.cur = idx;
        let mut c = cdb.to_vec();
        c.resize(c.len().max(cdb_len(cdb.first().copied().unwrap_or(0))), 0);
        self.cdb = c;
        self.execute();
        if id & 7 != 0 {
            if self.host_log.len() >= 2000 {
                self.host_log.drain(..1000);
            }
            self.host_log.push((id & 7, cdb.to_vec(), self.status));
        }
        Some(match self.phase {
            Phase::DataIn => HostXfer::In(std::mem::take(&mut self.data)),
            Phase::DataOut => HostXfer::Out(self.write.map_or(0, |w| w.1)),
            _ => HostXfer::None,
        })
    }

    /// The data a [`HostXfer::Out`] command asked for.
    pub fn host_supply(&mut self, data: &[u8]) {
        self.data = data.to_vec();
        self.finish_write();
    }

    /// The status byte of the command run by [`Ncr5380::host_begin`]; the
    /// bus is free again afterwards.
    pub fn host_status(&mut self) -> u8 {
        self.phase = Phase::Free;
        self.req = false;
        self.data.clear();
        self.status
    }

    /// The sparse image behind the disk at `id`, if it has one.
    pub fn sparse_at(&self, id: u8) -> Option<&mac_core::sparse::SparseImage> {
        self.targets
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.image.as_sparse())
    }

    /// The disk's current contents (writes are applied to it).
    pub fn disk(&self) -> Option<&[u8]> {
        self.disk_at(self.targets.first()?.id)
    }

    /// The contents of the disk at SCSI ID `id`.
    pub fn disk_at(&self, id: u8) -> Option<&[u8]> {
        self.targets
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.image.as_slice())
    }

    /// How many FORMAT UNIT commands the disk at `id` has completed.
    pub fn formats_at(&self, id: u8) -> u32 {
        self.targets
            .iter()
            .find(|t| t.id == id)
            .map_or(0, |t| t.formats)
    }

    fn current(&self) -> Option<&Target> {
        self.targets.get(self.cur)
    }

    fn target_active(&self) -> bool {
        !matches!(self.phase, Phase::Free)
    }

    /// Signals on the bus as the initiator sees them (CSBR).
    fn bus_status(&self) -> u8 {
        let mut v = 0;
        if self.icr & 0x80 != 0 {
            v |= 0x80; // RST
        }
        if self.icr & 0x08 != 0 || self.target_active() {
            v |= 0x40; // BSY
        }
        if self.icr & 0x04 != 0 {
            v |= 0x02; // SEL
        }
        if self.target_active() {
            if self.req {
                v |= 0x20;
            }
            let b = self.phase.bits();
            v |= (b & 1) << 2 | ((b >> 1) & 1) << 3 | ((b >> 2) & 1) << 4;
        }
        v
    }

    fn phase_match(&self) -> bool {
        self.target_active() && self.phase.bits() == self.tcr & 7
    }

    fn drq(&self) -> bool {
        self.mode & 0x02 != 0
            && ((self.dma_active
                && self.req
                && matches!(self.phase, Phase::DataIn | Phase::DataOut))
                || self.send_done)
    }

    fn current_data_byte(&self) -> u8 {
        match self.phase {
            Phase::DataIn => self.data.get(self.pos).copied().unwrap_or(0),
            Phase::Status => self.status,
            _ => 0,
        }
    }

    /// Read register `reg`. With `dack` (a pseudo-DMA access, `/DACK`
    /// asserted) the chip ignores the register lines and the access is a
    /// data transfer from Input Data with its handshake: the SE's ROM reads
    /// at register 6's address (`$580260`), the Plus's at register 0's
    /// (`$580200`).
    pub fn read(&mut self, reg: u8, dack: bool) -> u8 {
        let reg = if dack { 6 } else { reg };
        match reg & 7 {
            0 => self.current_data_byte(),
            1 => {
                // AIP is set once arbitration was requested on a free bus.
                (self.icr & 0x9F) | if self.mode & 0x01 != 0 { 0x40 } else { 0 }
            }
            2 => self.mode,
            3 => self.tcr,
            4 => self.bus_status(),
            5 => {
                let mut v = 0;
                if self.drq() {
                    v |= 0x40;
                }
                if self.phase_match() {
                    v |= 0x08;
                }
                if self.icr & 0x10 != 0 {
                    v |= 0x01;
                }
                v
            }
            6 => {
                let b = self.current_data_byte();
                if dack && self.phase == Phase::DataIn && self.req {
                    self.accept_byte();
                    self.finish_handshake();
                }
                b
            }
            _ => 0,
        }
    }

    /// Write register `reg`. With `dack` the access is a data transfer to
    /// Output Data with its handshake, whatever the register lines say.
    pub fn write(&mut self, reg: u8, dack: bool, val: u8) {
        let reg = if dack { 0 } else { reg };
        match reg & 7 {
            0 => {
                self.odr = val;
                if dack && self.phase == Phase::DataOut && self.req {
                    self.accept_byte();
                    self.finish_handshake();
                    // The last byte: the chip is ready for another one.
                    self.send_done = self.phase != Phase::DataOut;
                }
            }
            1 => {
                self.icr = val;
                self.update();
            }
            2 => {
                self.mode = val;
                if val & 0x02 == 0 {
                    self.dma_active = false;
                    self.send_done = false;
                }
            }
            3 => self.tcr = val,
            4 => self.ser = val,
            5 | 7 => {
                // Start DMA send / initiator receive.
                self.dma_active = true;
                self.send_done = false;
            }
            _ => {}
        }
    }

    /// React to a change of the initiator-driven lines.
    fn update(&mut self) {
        let sel = self.icr & 0x04 != 0;
        let bsy = self.icr & 0x08 != 0;
        let data_bus = self.icr & 0x01 != 0;
        match self.phase {
            Phase::Free => {
                if sel && !bsy && data_bus {
                    if let Some(i) = self
                        .targets
                        .iter()
                        .position(|t| self.odr & (1 << t.id) != 0)
                    {
                        self.cur = i;
                        let id = self.targets[i].id;
                        self.trim_log();
                        self.selections.push((id, self.commands.len()));
                        self.phase = Phase::Selected;
                    }
                }
            }
            Phase::Selected if !sel => {
                self.phase = Phase::Command;
                self.req = true;
                self.cdb.clear();
            }
            _ => {}
        }
        if self.icr & 0x80 != 0 {
            self.reset_bus();
        }
        let ack = self.icr & 0x10 != 0;
        if ack != self.prev_ack {
            self.prev_ack = ack;
            if ack {
                if self.req {
                    self.accept_byte();
                }
            } else {
                self.finish_handshake();
            }
        }
    }

    fn reset_bus(&mut self) {
        self.phase = Phase::Free;
        self.req = false;
        self.dma_active = false;
    }

    /// A byte was transferred (ACK seen with REQ, or a DACK access).
    fn accept_byte(&mut self) {
        self.req = false;
        match self.phase {
            Phase::Command => self.cdb.push(self.odr_for_command()),
            Phase::DataIn => self.pos += 1,
            Phase::DataOut => self.data.push(self.odr),
            _ => {}
        }
    }

    fn odr_for_command(&self) -> u8 {
        self.odr
    }

    /// ACK released (or a DMA transfer completed): move on.
    fn finish_handshake(&mut self) {
        match self.phase {
            Phase::Command => {
                let need = self.cdb.first().map_or(6, |&op| cdb_len(op));
                if self.cdb.len() >= need {
                    self.execute();
                } else {
                    self.req = true;
                }
            }
            Phase::DataIn => {
                if self.pos >= self.data.len() {
                    self.enter(Phase::Status);
                } else {
                    self.req = true;
                }
            }
            Phase::DataOut => {
                let expected = self.write.map_or(0, |w| w.1);
                if self.data.len() >= expected {
                    self.finish_write();
                } else {
                    self.req = true;
                }
            }
            Phase::Status => self.enter(Phase::MsgIn),
            Phase::MsgIn => {
                self.phase = Phase::Free;
                self.req = false;
                self.dma_active = false;
            }
            _ => {}
        }
    }

    fn enter(&mut self, p: Phase) {
        self.phase = p;
        self.req = true;
        if matches!(p, Phase::Status | Phase::MsgIn) {
            self.dma_active = false;
        }
    }

    fn check_condition(&mut self, sense: Sense) {
        let cur = self.cur;
        if let Some(t) = self.targets.get_mut(cur) {
            t.sense = sense;
            if self.check_log.len() >= CHECK_LOG {
                self.check_log.pop_front();
            }
            let op = self.cdb.first().copied().unwrap_or(0);
            // (The pending-unit-attention marker bit is not part of the key.)
            self.check_log
                .push_back((t.id, op, sense.0 & 0x0F, sense.1));
            self.checks += 1;
        }
        self.status = 2;
        self.data.clear();
        self.enter(Phase::Status);
    }

    /// Keep the command log bounded: with [`COMMAND_LOG`] entries the older
    /// half is dropped, and the selections that pointed into it with them.
    fn trim_log(&mut self) {
        if self.commands.len() < COMMAND_LOG {
            return;
        }
        let cut = COMMAND_LOG / 2;
        self.commands.drain(..cut);
        self.selections.retain(|s| s.1 >= cut);
        for s in &mut self.selections {
            s.1 -= cut;
        }
    }

    fn execute(&mut self) {
        let cdb = self.cdb.clone();
        self.trim_log();
        self.commands.push(cdb.clone());
        self.status = 0;
        self.data.clear();
        self.pos = 0;
        self.write = None;
        if self.current().is_some_and(|t| t.cd.is_some()) {
            return self.execute_cd(&cdb);
        }
        let blocks = self.current().map_or(0, |t| t.image.len() / BLOCK);
        let read_blocks = |lba: usize, n: usize, me: &Self| -> Option<Vec<u8>> {
            let t = me.current()?;
            let (s, e) = (lba * BLOCK, (lba + n) * BLOCK);
            if e <= t.image.len() {
                t.image.read(s, e - s)
            } else {
                None
            }
        };
        // Ops that need a CDB longer than the one received are rejected here
        // (cdb_len() is by group, so the CDB is always complete).
        match cdb[0] {
            // TEST UNIT READY, START/STOP, PREVENT/ALLOW REMOVAL, RESERVE,
            // RELEASE, SEND DIAGNOSTIC, SEEK(6/10), REZERO: nothing to do.
            0x00 | 0x01 | 0x0B | 0x16 | 0x17 | 0x1B | 0x1D | 0x1E | 0x2B => {
                self.enter(Phase::Status);
            }
            0x03 => {
                // REQUEST SENSE: report and clear the last error.
                let cur = self.cur;
                let (key, asc, ascq) = self
                    .targets
                    .get_mut(cur)
                    .map_or(NO_SENSE, |t| std::mem::replace(&mut t.sense, NO_SENSE));
                let len = if cdb[4] == 0 { 4 } else { usize::from(cdb[4]) }.min(18);
                let mut d = vec![0u8; 18];
                d[0] = 0x70;
                d[2] = key;
                d[7] = 10;
                d[12] = asc;
                d[13] = ascq;
                d.truncate(len);
                self.begin_data_in(d);
            }
            0x04 => {
                // FORMAT UNIT: with FmtData a defect list header follows.
                if cdb[1] & 0x10 != 0 {
                    self.write = Some((Out::FormatHeader, 4));
                    self.enter(Phase::DataOut);
                } else {
                    self.format_unit();
                }
            }
            0x12 => {
                let mut d = vec![0u8; 36];
                d[4] = 31;
                let (vendor, product) = self.disk_identity.unwrap_or(DISK_IDENTITY);
                d[8..16].copy_from_slice(&vendor);
                d[16..32].copy_from_slice(&product);
                d[32..36].copy_from_slice(b"1.0 ");
                d.truncate(usize::from(cdb[4]).min(36));
                self.begin_data_in(d);
            }
            0x1A => self.mode_sense(&cdb),
            0x25 => {
                let last = (blocks as u32).saturating_sub(1);
                let mut d = last.to_be_bytes().to_vec();
                d.extend_from_slice(&(BLOCK as u32).to_be_bytes());
                self.begin_data_in(d);
            }
            0x08 | 0x28 => {
                let (lba, n) = if cdb[0] == 0x08 {
                    (read6_lba(&cdb), read6_count(&cdb))
                } else {
                    (
                        read10_lba(&cdb),
                        usize::from(cdb[7]) << 8 | usize::from(cdb[8]),
                    )
                };
                match read_blocks(lba, n, self) {
                    Some(d) if n > 0 => {
                        self.blocks_read += n as u64;
                        self.begin_data_in(d);
                    }
                    Some(_) => self.enter(Phase::Status),
                    None => self.check_condition(LBA_RANGE),
                }
            }
            0x0A | 0x2A => {
                let (lba, n) = if cdb[0] == 0x0A {
                    (read6_lba(&cdb), read6_count(&cdb))
                } else {
                    (
                        read10_lba(&cdb),
                        usize::from(cdb[7]) << 8 | usize::from(cdb[8]),
                    )
                };
                if n == 0 {
                    self.enter(Phase::Status);
                } else if (lba + n) > blocks {
                    self.check_condition(LBA_RANGE);
                } else {
                    self.write = Some((Out::Blocks(lba), n * BLOCK));
                    self.enter(Phase::DataOut);
                }
            }
            0x2F => {
                // VERIFY: range check; with BytChk the host sends the data
                // to compare against.
                let lba = read10_lba(&cdb);
                let n = usize::from(cdb[7]) << 8 | usize::from(cdb[8]);
                if lba + n > blocks {
                    self.check_condition(LBA_RANGE);
                } else if cdb[1] & 0x02 != 0 && n > 0 {
                    self.write = Some((Out::Verify(lba), n * BLOCK));
                    self.enter(Phase::DataOut);
                } else {
                    self.enter(Phase::Status);
                }
            }
            0x37 => {
                // READ DEFECT DATA: an empty list.
                let len = (usize::from(cdb[7]) << 8 | usize::from(cdb[8])).min(4);
                let mut d = vec![0, cdb[2] & 7, 0, 0];
                d.truncate(len);
                self.begin_data_in(d);
            }
            0x15 => {
                // MODE SELECT(6): the parameter list follows.
                let n = usize::from(cdb[4]);
                if n == 0 {
                    self.enter(Phase::Status);
                } else {
                    self.write = Some((Out::ModeSelect, n));
                    self.enter(Phase::DataOut);
                }
            }
            _ => self.check_condition(INVALID_OPCODE),
        }
    }

    /// Commands of a CD-ROM target.
    fn execute_cd(&mut self, cdb: &[u8]) {
        let cur = self.cur;
        let (block, medium) = self
            .current()
            .and_then(|t| t.cd.as_ref())
            .map_or((BLOCK, false), |c| (c.block, c.medium));
        let blocks = self.current().map_or(0, |t| t.image.len() / block);
        let op = cdb[0];
        if matches!(op, 0x00 | 0x1E) || (op == 0x1A && cdb[2] & 0x3F == 0x30) {
            if let Some(t) = self.targets.get(cur) {
                self.cd_driver |= 1 << (t.id & 7);
            }
        }
        // INQUIRY and REQUEST SENSE always work; everything else first
        // reports a pending UNIT ATTENTION, once, then needs a disc.
        if !matches!(op, 0x03 | 0x12) {
            if let Some(t) = self.targets.get_mut(cur) {
                if t.sense.0 == UA_PENDING {
                    // Reported now; the sense data stays for a REQUEST SENSE.
                    let s = (UNIT_ATTENTION, t.sense.1, t.sense.2);
                    return self.check_condition(s);
                }
                if t.sense.0 == UNIT_ATTENTION {
                    // Reported by the last command and not asked for: the
                    // condition ends with this command.
                    t.sense = NO_SENSE;
                }
            }
            // MODE SENSE/SELECT, PREVENT/ALLOW and START/STOP answer
            // without a disc (a driver identifies an empty drive by its
            // mode pages).
            if !medium && !matches!(op, 0x1E | 0x1A | 0x15 | 0x1B) {
                return self.check_condition((NOT_READY, 0x3A, 0)); // medium not present
            }
        }
        // The audio commands (and READ TOC of a disc with audio tracks).
        let reply = self
            .targets
            .get_mut(cur)
            .and_then(|t| t.cd.as_mut())
            .and_then(|c| c.audio.command(cdb));
        if let Some(reply) = reply {
            use crate::cd_audio::Reply;
            return match reply {
                Reply::Data(d) => self.begin_data_in(d),
                Reply::Done => self.enter(Phase::Status),
                Reply::Check(s) => self.check_condition(s),
            };
        }
        match op {
            // TEST UNIT READY, RESERVE, RELEASE, SEEK, SEND DIAGNOSTIC, REZERO.
            0x00 | 0x01 | 0x16 | 0x17 | 0x1D | 0x2B => self.enter(Phase::Status),
            0x03 => {
                let (key, asc, ascq) = self
                    .targets
                    .get_mut(cur)
                    .map_or(NO_SENSE, |t| std::mem::replace(&mut t.sense, NO_SENSE));
                // (A unit attention not reported yet is reported here.)
                let key = key & 0x7F;
                let len = if cdb[4] == 0 { 4 } else { usize::from(cdb[4]) }.min(18);
                let mut d = vec![0u8; 18];
                d[0] = 0x70;
                d[2] = key;
                d[7] = 10;
                d[12] = asc;
                d[13] = ascq;
                d.truncate(len);
                self.begin_data_in(d);
            }
            0x12 => {
                let mut d = vec![0u8; 36];
                d[0] = 0x05; // CD-ROM
                d[1] = 0x80; // removable
                d[2] = 0x02; // SCSI-2
                d[3] = 0x02; // response data format
                d[4] = 31;
                d[8..16].copy_from_slice(b"APPLE   ");
                d[16..32].copy_from_slice(b"CD-ROM CD 300   ");
                d[32..36].copy_from_slice(b"3.1 ");
                d.truncate(usize::from(cdb[4]).min(36));
                self.begin_data_in(d);
            }
            // PREVENT / ALLOW MEDIUM REMOVAL.
            0x1E => {
                if let Some(c) = self.targets.get_mut(cur).and_then(|t| t.cd.as_mut()) {
                    c.prevent = cdb[4] & 1 != 0;
                }
                self.enter(Phase::Status);
            }
            // START/STOP UNIT: LoEj with start clear ejects the disc.
            0x1B => {
                if cdb[4] & 0x03 == 0x02 {
                    let prevented = self
                        .targets
                        .get(cur)
                        .and_then(|t| t.cd.as_ref())
                        .is_some_and(|c| c.prevent);
                    if prevented {
                        return self.check_condition((ILLEGAL_REQUEST, 0x53, 2));
                    }
                    if let Some(t) = self.targets.get_mut(cur) {
                        if let Some(c) = t.cd.as_mut() {
                            c.medium = false;
                            c.audio.set_disc(None);
                        }
                        t.image = DiskStore::Mem(Vec::new());
                    }
                } else if cdb[4] & 0x01 == 0 {
                    // A stop ends a play.
                    if let Some(c) = self.targets.get_mut(cur).and_then(|t| t.cd.as_mut()) {
                        c.audio.stop();
                    }
                }
                self.enter(Phase::Status);
            }
            0x25 => {
                let last = (blocks as u32).saturating_sub(1);
                let mut d = last.to_be_bytes().to_vec();
                d.extend_from_slice(&(block as u32).to_be_bytes());
                self.begin_data_in(d);
            }
            0x08 | 0x28 => {
                let (lba, n) = if op == 0x08 {
                    (read6_lba(cdb), read6_count(cdb))
                } else {
                    (
                        read10_lba(cdb),
                        usize::from(cdb[7]) << 8 | usize::from(cdb[8]),
                    )
                };
                if n == 0 {
                    return self.enter(Phase::Status);
                }
                let data = self.current().and_then(|t| {
                    let (s, e) = (lba * block, (lba + n) * block);
                    (e <= t.image.len())
                        .then(|| t.image.read(s, e - s))
                        .flatten()
                });
                match data {
                    Some(d) => {
                        self.blocks_read += (n * block / BLOCK) as u64;
                        self.begin_data_in(d);
                    }
                    None => self.check_condition(LBA_RANGE),
                }
            }
            // A swallowing drive takes the data of WRITE(6/10) and drops it.
            0x0A | 0x2A if self.cd_swallow_writes => {
                let n = if op == 0x0A {
                    read6_count(cdb)
                } else {
                    usize::from(cdb[7]) << 8 | usize::from(cdb[8])
                };
                if n == 0 {
                    self.enter(Phase::Status);
                } else {
                    self.write = Some((Out::Discard, n * block));
                    self.enter(Phase::DataOut);
                }
            }
            // WRITE(6/10), FORMAT UNIT, VERIFY: a CD-ROM is read-only.
            0x0A | 0x2A | 0x04 | 0x2F => self.check_condition((DATA_PROTECT, 0x27, 0)),
            0x1A => {
                // MODE SENSE(6): header and one block descriptor.
                let mut d = vec![0u8; 12];
                d[0] = 11;
                d[1] = 0x01; // 120 mm CD-ROM, data only
                d[2] = 0x80; // write protected
                d[3] = 8;
                d[5..8].copy_from_slice(&(blocks as u32).to_be_bytes()[1..]);
                d[9..12].copy_from_slice(&(block as u32).to_be_bytes()[1..]);
                // Apple's signature page: Apple's CD-ROM drivers ask for it
                // (36 bytes) to know the drive as one of Apple's.
                let code = cdb[2] & 0x3F;
                if matches!(code, 0x01 | 0x3F) {
                    // Read error recovery: 8 retries.
                    d.extend_from_slice(&[0x01, 0x06, 0, 8, 0, 0, 0, 0]);
                }
                if matches!(code, 0x0E | 0x3F) {
                    // CD audio control: ports 0 and 1 to channels 0 and 1 at
                    // their volumes (full until MODE SELECT sets them; the
                    // driver reads it when it finds the drive).
                    let page = self
                        .current()
                        .and_then(|t| t.cd.as_ref())
                        .map(|c| c.audio.audio_page())
                        .unwrap_or_default();
                    d.extend_from_slice(&page);
                }
                if matches!(code, 0x30 | 0x3F) {
                    d.extend_from_slice(&[0x30, 0x16]);
                    d.extend_from_slice(b"APPLE COMPUTER, INC   ");
                }
                d[0] = (d.len() - 1) as u8;
                d.truncate(usize::from(cdb[4]));
                self.begin_data_in(d);
            }
            0x15 => {
                let n = usize::from(cdb[4]);
                if n == 0 {
                    self.enter(Phase::Status);
                } else {
                    self.write = Some((Out::ModeSelect, n));
                    self.enter(Phase::DataOut);
                }
            }
            // READ TOC: one data track.
            0x43 => {
                let total = ((blocks * block) / 2048) as u32;
                let lead_out = if cdb[1] & 2 != 0 {
                    let f = total + 150;
                    vec![0, (f / 4500) as u8, ((f / 75) % 60) as u8, (f % 75) as u8]
                } else {
                    total.to_be_bytes().to_vec()
                };
                let mut d = vec![0, 18, 1, 1];
                d.extend_from_slice(&[0, 0x14, 1, 0, 0, 0, 0, 0]);
                d.extend_from_slice(&[0, 0x14, 0xAA, 0]);
                d.extend_from_slice(&lead_out);
                let len = (usize::from(cdb[7]) << 8 | usize::from(cdb[8])).min(d.len());
                d.truncate(len);
                self.begin_data_in(d);
            }
            _ => self.check_condition(INVALID_OPCODE),
        }
    }

    /// MODE SELECT(6) on a CD-ROM: only the block length of the block
    /// descriptor matters (512 or 2048).
    fn cd_mode_select(&mut self, data: &[u8]) {
        // The audio control page sets the player's volumes.
        let mut at = 4 + data.get(3).map_or(0, |&n| usize::from(n));
        while at + 2 <= data.len() {
            let (code, len) = (data[at] & 0x3F, usize::from(data[at + 1]));
            let page = &data[at + 2..(at + 2 + len).min(data.len())];
            if code == 0x0E {
                let cur = self.cur;
                if let Some(c) = self.targets.get_mut(cur).and_then(|t| t.cd.as_mut()) {
                    c.audio.set_audio_page(page);
                }
            }
            at += 2 + len;
        }
        if data.len() >= 12 && data[3] >= 8 {
            let bs =
                usize::from(data[9]) << 16 | usize::from(data[10]) << 8 | usize::from(data[11]);
            if bs == BLOCK || bs == 2048 {
                let cur = self.cur;
                if let Some(c) = self.targets.get_mut(cur).and_then(|t| t.cd.as_mut()) {
                    c.block = bs;
                }
            } else if bs != 0 {
                return self.check_condition(INVALID_PARAMS);
            }
        }
        self.enter(Phase::Status);
    }

    /// FORMAT UNIT: the medium is erased.
    fn format_unit(&mut self) {
        let cur = self.cur;
        if let Some(t) = self.targets.get_mut(cur) {
            t.image.zero();
            t.formats += 1;
        }
        self.enter(Phase::Status);
    }

    /// The default contents of a mode page (bytes after the 2-byte header),
    /// or `None` for a page the drive does not have.
    fn default_page(code: u8, blocks: usize) -> Option<Vec<u8>> {
        const SECTORS: usize = 32;
        const HEADS: usize = 4;
        let mut d;
        match code {
            // Read-write error recovery.
            0x01 => {
                d = vec![0u8; 10];
                d[0] = 0xC0; // AWRE, ARRE
                d[1] = 8; // read retries
                d[8] = 8; // write retries
            }
            // Format parameters.
            0x03 => {
                d = vec![0u8; 22];
                d[8..10].copy_from_slice(&(SECTORS as u16).to_be_bytes());
                d[10..12].copy_from_slice(&(BLOCK as u16).to_be_bytes());
                d[12..14].copy_from_slice(&1u16.to_be_bytes()); // interleave
                d[18] = 0x40; // hard-sectored
            }
            // Rigid disk geometry.
            0x04 => {
                d = vec![0u8; 22];
                let cyl = (blocks / (SECTORS * HEADS)) as u32;
                d[0..3].copy_from_slice(&cyl.to_be_bytes()[1..]);
                d[3] = HEADS as u8;
                d[18..20].copy_from_slice(&3600u16.to_be_bytes());
            }
            // Apple's signature page: Apple's own tools check for it.
            0x30 => d = b"APPLE COMPUTER, INC.".to_vec(),
            _ => return None,
        }
        Some(d)
    }

    /// MODE SENSE(6): header, one block descriptor, then the pages.
    fn mode_sense(&mut self, cdb: &[u8]) {
        let blocks = self.current().map_or(0, |t| t.image.len() / BLOCK);
        let code = cdb[2] & 0x3F;
        let order = [0x01u8, 0x03, 0x04, 0x30];
        let wanted: Vec<u8> = if code == 0x3F {
            order.to_vec()
        } else if order.contains(&code) {
            vec![code]
        } else if code == 0 {
            Vec::new() // header and descriptor only
        } else {
            self.check_condition(INVALID_CDB);
            return;
        };
        let dbd = cdb[1] & 0x08 != 0;
        let mut d = vec![0, 0, 0, if dbd { 0 } else { 8 }];
        if !dbd {
            d.push(0); // density
            d.extend_from_slice(&(blocks as u32).to_be_bytes()[1..]);
            d.push(0);
            d.extend_from_slice(&(BLOCK as u32).to_be_bytes()[1..]);
        }
        for c in wanted {
            let saved = self
                .current()
                .and_then(|t| t.pages.iter().find(|p| p.0 == c))
                .map(|p| p.1.clone());
            let Some(body) = saved.or_else(|| Self::default_page(c, blocks)) else {
                continue;
            };
            d.push(c);
            d.push(body.len() as u8);
            d.extend_from_slice(&body);
        }
        d[0] = (d.len() - 1) as u8;
        d.truncate(usize::from(cdb[4]));
        self.begin_data_in(d);
    }

    /// The MODE SELECT parameter list arrived: remember the pages and reject
    /// a block length the controller cannot honour.
    fn mode_select(&mut self, list: &[u8]) {
        let Some(&bdl) = list.get(3) else {
            return self.enter(Phase::Status);
        };
        let mut off = 4;
        if bdl >= 8 && list.len() >= 12 {
            let len = u32::from_be_bytes([0, list[9], list[10], list[11]]);
            if len != 0 && len as usize != BLOCK {
                return self.check_condition(INVALID_PARAMS);
            }
        }
        off += usize::from(bdl);
        let cur = self.cur;
        while off + 2 <= list.len() {
            let (code, len) = (list[off] & 0x3F, usize::from(list[off + 1]));
            let Some(body) = list.get(off + 2..off + 2 + len) else {
                return self.check_condition(INVALID_PARAMS);
            };
            if let Some(t) = self.targets.get_mut(cur) {
                match t.pages.iter_mut().find(|p| p.0 == code) {
                    Some(p) => p.1 = body.to_vec(),
                    None => t.pages.push((code, body.to_vec())),
                }
            }
            off += 2 + len;
        }
        self.enter(Phase::Status);
    }

    fn begin_data_in(&mut self, data: Vec<u8>) {
        if data.is_empty() {
            self.enter(Phase::Status);
        } else {
            self.data = data;
            self.pos = 0;
            self.enter(Phase::DataIn);
        }
    }

    fn finish_write(&mut self) {
        let Some((kind, len)) = self.write.take() else {
            self.data.clear();
            return self.enter(Phase::Status);
        };
        let data = std::mem::take(&mut self.data);
        let cur = self.cur;
        match kind {
            Out::Blocks(lba) => {
                if let Some(t) = self.targets.get_mut(cur) {
                    let s = lba * BLOCK;
                    t.image.write(s, &data[..len]);
                }
                self.blocks_written += (len / BLOCK) as u64;
                self.enter(Phase::Status);
            }
            Out::Discard => self.enter(Phase::Status),
            Out::ModeSelect if self.targets.get(cur).is_some_and(|t| t.cd.is_some()) => {
                self.cd_mode_select(&data);
            }
            Out::ModeSelect => self.mode_select(&data),
            Out::FormatHeader => {
                let list = usize::from(data[2]) << 8 | usize::from(data[3]);
                if list == 0 {
                    self.format_unit();
                } else {
                    // The defect list follows; keep the header in `data`.
                    self.data = data;
                    self.write = Some((Out::FormatList, 4 + list));
                    self.enter(Phase::DataOut);
                }
            }
            Out::FormatList => self.format_unit(),
            Out::Verify(lba) => {
                let same = self.targets.get(cur).is_some_and(|t| {
                    let s = lba * BLOCK;
                    t.image.matches(s, &data[..len])
                });
                if same {
                    self.enter(Phase::Status);
                } else {
                    self.check_condition((MISCOMPARE, 0x1D, 0));
                }
            }
        }
    }
}

/// Block address of a 6-byte READ/WRITE (21 bits).
fn read6_lba(cdb: &[u8]) -> usize {
    usize::from(cdb[1] & 0x1F) << 16 | usize::from(cdb[2]) << 8 | usize::from(cdb[3])
}

/// Block count of a 6-byte READ/WRITE (0 means 256).
fn read6_count(cdb: &[u8]) -> usize {
    if cdb[4] == 0 {
        256
    } else {
        usize::from(cdb[4])
    }
}

fn read10_lba(cdb: &[u8]) -> usize {
    u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]) as usize
}

#[cfg(test)]
mod tests;
