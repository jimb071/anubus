//! The I/O processors (IOPs) of the Quadra 900 (and IIfx): a 6502 with 32 KB
//! of its own RAM, which the host loads with firmware and then talks to
//! through message channels in that RAM. The Quadra 900 has two: the SCC IOP
//! (serial ports and LocalTalk) and the SWIM IOP (the floppy drives and ADB).
//!
//! **Host registers** (byte offsets from the IOP's base, `$50F0_C000` and
//! `$50F1_E000` on the Quadra 900): `$01`-`$02` the RAM address (a word
//! write at `$01` sets both), `$04` control and status, `$08` RAM data (the
//! address advances after each access while control bit 1 is set).
//!
//! **Control bits**: 0 bypass (the host reaches the SCC or SWIM directly), 1
//! auto-increment, 2 run (0 holds the 6502 in reset), 3 interrupt the IOP
//! (write 1), 4 INT0 and 5 INT1 (the IOP interrupts the host; the host
//! writes 1 to clear one).
//!
//! **Message channels** (Apple's IOP Manager in the Quadra ROM, traps `$A086`
//! to `$A088`): channels 1-7 in each direction. Host to IOP: the state byte
//! of channel `c` is at `$0200 + c`, its 32-byte message at `$0200 + 32c`;
//! IOP to host: `$0300 + c` and `$0300 + 32c`. `$0200` and `$0300` hold the
//! highest channel number the firmware serves. States: 0 idle, 1 new, 2
//! received, 3 complete. The host sends by writing the message, setting the
//! state to 1 and setting control bit 3; the IOP answers in the same buffer,
//! sets the state to 3 and raises INT0. The IOP sends by writing a message
//! in its area, setting the state to 1 and raising INT1; the host answers
//! there and sets the state to 3. At start-up the host writes 0 to `$031F`,
//! starts the 6502 and waits for the firmware to write `$FF` there.
//!
//! The 6502 and its firmware are not run: [`Iop`] keeps the RAM and the
//! mailbox, and [`SwimIop`] serves the messages the Quadra ROM's drivers
//! send to the SWIM IOP's firmware, at the level of those messages (ADB on
//! channel 3, the floppy drives on channel 2). Whatever the host downloads
//! stays in the RAM and is read back as written, which is all the ROM's
//! checks look at.

use std::collections::VecDeque;

use crate::adb::AdbTransceiver;

/// IOP RAM is addressed with 16 bits (the 6502 has 32 KB of it).
const RAM_BYTES: usize = 0x1_0000;
/// The length of every message.
pub const MSG_LEN: usize = 32;
/// The highest channel number the firmware serves.
pub const MAX_CHAN: u8 = 7;
/// Message states.
pub const IDLE: u8 = 0;
pub const NEW: u8 = 1;
pub const RECEIVED: u8 = 2;
pub const COMPLETE: u8 = 3;
/// Control register bits.
pub const CTRL_BYPASS: u8 = 0x01;
pub const CTRL_AUTOINC: u8 = 0x02;
pub const CTRL_RUN: u8 = 0x04;
pub const CTRL_IRQ: u8 = 0x08;
pub const CTRL_INT0: u8 = 0x10;
pub const CTRL_INT1: u8 = 0x20;
/// The byte the firmware sets to `$FF` once it runs.
pub const ALIVE: u16 = 0x031F;
/// The patch handshake byte (`IOPMoveData` kind 3).
pub const PATCH: u16 = 0x021F;

/// A message.
pub type Msg = [u8; MSG_LEN];

/// The host-to-IOP area: state byte and message of a channel.
fn send_state(chan: u8) -> u16 {
    0x0200 + u16::from(chan)
}
fn send_msg(chan: u8) -> u16 {
    0x0200 + 32 * u16::from(chan)
}
/// The IOP-to-host area.
fn recv_state(chan: u8) -> u16 {
    0x0300 + u16::from(chan)
}
fn recv_msg(chan: u8) -> u16 {
    0x0300 + 32 * u16::from(chan)
}

/// One IOP: its RAM, the host registers and the message mailbox.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Iop {
    ram: Vec<u8>,
    addr: u16,
    /// Bypass, auto-increment and run (bits 0-2).
    ctrl: u8,
    /// INT0 and INT1 (bits 4-5).
    int: u8,
    /// The host set control bit 3 and the firmware has not looked yet.
    kicked: bool,
    /// An interrupt was raised since the last `take_new_interrupt`.
    #[serde(default)]
    new_int: bool,
    /// Messages to the host waiting for their channel to be idle.
    outbox: VecDeque<(u8, Vec<u8>)>,
    /// Host register accesses nothing defined (offset, value, write),
    /// diagnostics.
    #[serde(skip)]
    pub misses: Vec<(u8, u8, bool)>,
}

impl Default for Iop {
    fn default() -> Self {
        Iop {
            ram: vec![0; RAM_BYTES],
            addr: 0,
            ctrl: 0,
            int: 0,
            kicked: false,
            new_int: false,
            outbox: VecDeque::new(),
            misses: Vec::new(),
        }
    }
}

impl Iop {
    pub fn new() -> Iop {
        Iop::default()
    }

    /// The control register as the host reads it.
    pub fn control(&self) -> u8 {
        self.ctrl | self.int
    }

    /// The 6502 runs (control bit 2).
    pub fn running(&self) -> bool {
        self.ctrl & CTRL_RUN != 0
    }

    /// The IOP's interrupt to the host (INT0 or INT1 pending).
    pub fn irq(&self) -> bool {
        self.int != 0
    }

    /// Whether an interrupt was raised since the last call (an edge, for
    /// a VIA input).
    pub fn take_new_interrupt(&mut self) -> bool {
        std::mem::take(&mut self.new_int)
    }

    /// Whether the host interrupted the IOP since the last call.
    pub fn take_kick(&mut self) -> bool {
        std::mem::take(&mut self.kicked)
    }

    /// A byte of the IOP's RAM.
    pub fn ram_byte(&self, a: u16) -> u8 {
        self.ram[usize::from(a)]
    }

    pub fn set_ram_byte(&mut self, a: u16, v: u8) {
        self.ram[usize::from(a)] = v;
    }

    pub fn read(&mut self, off: u8) -> u8 {
        match off {
            1 => (self.addr >> 8) as u8,
            2 => self.addr as u8,
            4 => self.control(),
            // The data register answers at all four bytes of its long word:
            // the IOP Manager moves messages with long moves, which reach the
            // byte-wide chip as four accesses at +8 to +$B.
            8..=0xB => {
                let v = self.ram[usize::from(self.addr)];
                self.advance();
                v
            }
            _ => {
                self.note(off, 0, false);
                0
            }
        }
    }

    pub fn write(&mut self, off: u8, v: u8) {
        match off {
            1 => self.addr = u16::from(v) << 8 | (self.addr & 0xFF),
            2 => self.addr = self.addr & 0xFF00 | u16::from(v),
            4 => {
                self.int &= !(v & (CTRL_INT0 | CTRL_INT1));
                let started = v & CTRL_RUN != 0 && !self.running();
                self.ctrl = v & (CTRL_BYPASS | CTRL_AUTOINC | CTRL_RUN);
                if started {
                    self.start();
                }
                if v & CTRL_IRQ != 0 && self.running() {
                    self.kicked = true;
                }
            }
            8..=0xB => {
                let a = self.addr;
                // The patch handshake: the host writes 1 and waits for the
                // firmware to stop and say so by changing the byte.
                let v = if a == PATCH && v == 1 && self.running() {
                    2
                } else {
                    v
                };
                self.ram[usize::from(a)] = v;
                self.advance();
            }
            _ => self.note(off, v, true),
        }
    }

    fn advance(&mut self) {
        if self.ctrl & CTRL_AUTOINC != 0 {
            self.addr = self.addr.wrapping_add(1);
        }
    }

    /// The firmware's start: it serves channels 1-7 both ways, every channel
    /// idle, and says it is alive.
    fn start(&mut self) {
        self.ram[0x0200] = MAX_CHAN;
        self.ram[0x0300] = MAX_CHAN;
        for c in 1..=MAX_CHAN {
            self.ram[usize::from(send_state(c))] = IDLE;
            self.ram[usize::from(recv_state(c))] = IDLE;
        }
        self.ram[usize::from(ALIVE)] = 0xFF;
        self.int = 0;
        self.outbox.clear();
    }

    fn raise(&mut self, bit: u8) {
        self.int |= bit;
        self.new_int = true;
    }

    fn msg_at(&self, a: u16) -> Msg {
        let mut m = [0; MSG_LEN];
        let a = usize::from(a);
        m.copy_from_slice(&self.ram[a..a + MSG_LEN]);
        m
    }

    /// The host's new messages: (channel, message), each marked received.
    pub fn take_sends(&mut self) -> Vec<(u8, Msg)> {
        let mut out = Vec::new();
        if !self.running() {
            return out;
        }
        for c in 1..=MAX_CHAN {
            if self.ram[usize::from(send_state(c))] == NEW {
                self.ram[usize::from(send_state(c))] = RECEIVED;
                out.push((c, self.msg_at(send_msg(c))));
            }
        }
        out
    }

    /// Answer a host message: the reply goes in its buffer, the channel is
    /// complete and INT0 tells the host.
    pub fn complete_send(&mut self, chan: u8, reply: &[u8]) {
        let a = usize::from(send_msg(chan));
        let n = reply.len().min(MSG_LEN);
        self.ram[a..a + n].copy_from_slice(&reply[..n]);
        self.ram[usize::from(send_state(chan))] = COMPLETE;
        self.raise(CTRL_INT0);
    }

    /// The host's answers to the IOP's messages: (channel, answer), each
    /// channel made idle again; then messages waiting for those channels go.
    pub fn take_replies(&mut self) -> Vec<(u8, Msg)> {
        let mut out = Vec::new();
        if !self.running() {
            return out;
        }
        for c in 1..=MAX_CHAN {
            if self.ram[usize::from(recv_state(c))] == COMPLETE {
                self.ram[usize::from(recv_state(c))] = IDLE;
                out.push((c, self.msg_at(recv_msg(c))));
            }
        }
        self.pump();
        out
    }

    /// Whether the IOP-to-host channel is free (no message the host has not
    /// answered, none waiting).
    pub fn channel_free(&self, chan: u8) -> bool {
        self.ram[usize::from(recv_state(chan))] == IDLE
            && !self.outbox.iter().any(|(c, _)| *c == chan)
    }

    /// Send a message to the host on `chan`: now if the channel is idle,
    /// else once the host has answered the one before.
    pub fn post(&mut self, chan: u8, msg: &[u8]) {
        self.outbox.push_back((chan, msg.to_vec()));
        self.pump();
    }

    fn pump(&mut self) {
        if !self.running() {
            return;
        }
        let mut i = 0;
        while i < self.outbox.len() {
            let chan = self.outbox[i].0;
            if self.ram[usize::from(recv_state(chan))] == IDLE {
                let (_, msg) = self.outbox.remove(i).expect("index checked");
                let a = usize::from(recv_msg(chan));
                let n = msg.len().min(MSG_LEN);
                self.ram[a..a + MSG_LEN].fill(0);
                self.ram[a..a + n].copy_from_slice(&msg[..n]);
                self.ram[usize::from(recv_state(chan))] = NEW;
                self.raise(CTRL_INT1);
            } else {
                i += 1;
            }
        }
    }

    fn note(&mut self, off: u8, v: u8, w: bool) {
        if self.misses.len() < 64 {
            self.misses.push((off, v, w));
        }
    }
}

// ---- the SWIM IOP's firmware, at the level of its messages ----------------

/// The ADB channel of the SWIM IOP.
pub const ADB_CHAN: u8 = 3;
/// The floppy drives' channel of the SWIM IOP.
pub const SWIM_CHAN: u8 = 2;

/// ADB message flags.
pub const ADB_EXPLICIT: u8 = 0x80;
pub const ADB_AUTOPOLL: u8 = 0x40;
pub const ADB_SET_AUTOPOLL: u8 = 0x20;
pub const ADB_SRQ: u8 = 0x04;
pub const ADB_TIMEOUT: u8 = 0x02;

/// Floppy commands (byte 0 of a channel-2 message).
pub mod swim_cmd {
    pub const INIT: u8 = 0x01;
    pub const SHUTDOWN: u8 = 0x02;
    pub const START_POLL: u8 = 0x03;
    pub const STOP_POLL: u8 = 0x04;
    pub const SET_TAG_BUFFER: u8 = 0x05;
    pub const STATUS: u8 = 0x06;
    pub const EJECT: u8 = 0x07;
    pub const FORMAT: u8 = 0x08;
    pub const FORMAT_VERIFY: u8 = 0x09;
    pub const WRITE: u8 = 0x0A;
    pub const READ: u8 = 0x0B;
    pub const READ_VERIFY: u8 = 0x0C;
    pub const CACHE_CONTROL: u8 = 0x0D;
    pub const TAG_BUFFER_CONTROL: u8 = 0x0E;
    pub const GET_ICON: u8 = 0x0F;
    /// From the IOP: a disk went in. The ROM's handler ($4086_C986) posts a
    /// disk-inserted event whose message is the drive number. (With 2 the
    /// event's high word is -1, an error, and the File Manager's event filter
    /// at $4081_C7FC ejects the disk instead of mounting it.)
    pub const DISK_INSERTED: u8 = 0x01;
}

/// The drive kind the firmware reports for both drives: an FDHD SuperDrive
/// (400K, 800K and 1.44 MB disks).
pub const DRIVE_SUPERDRIVE: u8 = 4;

/// Mac OS error codes the firmware returns.
const NO_ERR: i16 = 0;
const PARAM_ERR: i16 = -50;
const NS_DRV_ERR: i16 = -56;
const OFF_LIN_ERR: i16 = -65;
const SECT_NF_ERR: i16 = -81;

/// Guest memory as the floppy firmware moves data to and from it (the host
/// buffer addresses in read and write commands).
pub trait HostMemory {
    fn read8(&mut self, a: u32) -> u8;
    fn write8(&mut self, a: u32, v: u8);
}

/// What one service of the floppy channel did, for the machine's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FloppyIo {
    /// Sectors read and written: `[drive 1, drive 2][read, write]`.
    pub sectors: [[u64; 2]; 2],
}

/// The SWIM IOP's firmware: ADB with autopolling and the two floppy drives.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct SwimIop {
    /// The ADB addresses autopolled (bit n = address n) and whether
    /// autopolling is on.
    pub autopoll_map: u16,
    pub autopoll: bool,
    /// The host has asked to be told about disks going in.
    pub polling: bool,
    /// The drives whose disk the host knows about (an insertion message was
    /// sent, or it asked for status since the disk went in).
    pub known: [bool; 2],
    /// The disk in the drive has been read or written since it went in.
    pub accessed: [bool; 2],
    /// Messages served, by channel (diagnostics).
    #[serde(skip)]
    pub served: [u32; 8],
    /// The last commands on the floppy channel (diagnostics).
    #[serde(skip)]
    pub swim_log: Vec<(u8, u8, i16)>,
}

impl SwimIop {
    pub fn new() -> SwimIop {
        SwimIop::default()
    }

    /// Serve what the host sent and answered. `disks` are the two drives'
    /// disks (drive 1, drive 2); `ejected` receives a disk the host ejects.
    pub fn service(
        &mut self,
        iop: &mut Iop,
        adb: &mut AdbTransceiver,
        disks: [&mut Option<Vec<u8>>; 2],
        ejected: [&mut Option<Vec<u8>>; 2],
        mem: &mut dyn HostMemory,
    ) -> FloppyIo {
        let mut io = FloppyIo::default();
        let [d1, d2] = disks;
        let [e1, e2] = ejected;
        let mut disks = [d1, d2];
        let mut ejected = [e1, e2];
        for (chan, msg) in iop.take_sends() {
            self.served[usize::from(chan)] += 1;
            let reply = match chan {
                ADB_CHAN => {
                    let result = self.adb_message(adb, &msg);
                    if let Some(r) = result {
                        iop.post(ADB_CHAN, &r);
                    }
                    msg
                }
                SWIM_CHAN => self.floppy_message(&msg, &mut disks, &mut ejected, mem, &mut io),
                _ => msg,
            };
            iop.complete_send(chan, &reply);
        }
        for (chan, answer) in iop.take_replies() {
            // The ADB Manager's answer to an autopoll or a result carries
            // its next command.
            if chan == ADB_CHAN {
                if let Some(r) = self.adb_message(adb, &answer) {
                    iop.post(ADB_CHAN, &r);
                }
            }
        }
        if self.polling {
            for (i, d) in disks.iter().enumerate() {
                if d.is_none() {
                    self.known[i] = false;
                }
            }
        }
        io
    }

    /// A tick of the firmware's own loop: autopoll ADB and look for disks.
    pub fn tick(&mut self, iop: &mut Iop, adb: &mut AdbTransceiver, disks: [&Option<Vec<u8>>; 2]) {
        if !iop.running() {
            return;
        }
        if self.autopoll && self.autopoll_map != 0 && iop.channel_free(ADB_CHAN) {
            if let Some(m) = self.autopoll_once(adb) {
                iop.post(ADB_CHAN, &m);
            }
        }
        if self.polling {
            for (i, d) in disks.iter().enumerate() {
                if d.is_some() && !self.known[i] && iop.channel_free(SWIM_CHAN) {
                    self.known[i] = true;
                    self.accessed[i] = false;
                    let mut m = [0u8; MSG_LEN];
                    m[0] = swim_cmd::DISK_INSERTED;
                    m[1] = i as u8 + 1;
                    Self::fill_status(&mut m, i, d.as_deref(), false);
                    iop.post(SWIM_CHAN, &m);
                }
                if d.is_none() {
                    self.known[i] = false;
                }
            }
        }
    }

    // ---- ADB ------------------------------------------------------------

    /// One ADB message from the host (a send or the answer to one of ours):
    /// returns the message to send back, if any.
    fn adb_message(&mut self, adb: &mut AdbTransceiver, msg: &[u8]) -> Option<Msg> {
        let flags = msg[0];
        if flags & ADB_SET_AUTOPOLL != 0 {
            self.autopoll_map = u16::from_be_bytes([msg[3], msg[4]]);
        }
        if flags & (ADB_SET_AUTOPOLL | ADB_EXPLICIT) != 0 {
            self.autopoll = flags & ADB_AUTOPOLL != 0 || flags & ADB_SET_AUTOPOLL != 0;
        }
        if flags & ADB_EXPLICIT == 0 {
            return None;
        }
        let count = usize::from(msg[1]).min(8);
        let cmd = msg[2];
        let mut r = [0u8; MSG_LEN];
        r[2] = cmd;
        let talk = (cmd >> 2) & 3 == 3;
        match adb.egret_command(cmd, &msg[3..3 + count]) {
            Some(data) if talk && !data.is_empty() => {
                let n = data.len().min(8);
                r[0] = ADB_EXPLICIT;
                r[1] = n as u8;
                r[3..3 + n].copy_from_slice(&data[..n]);
            }
            Some(_) if !talk => r[0] = ADB_EXPLICIT,
            _ => r[0] = ADB_EXPLICIT | ADB_TIMEOUT,
        }
        if adb.pending_input_address().is_some() {
            r[0] |= ADB_SRQ;
        }
        Some(r)
    }

    /// Talk register 0 of the autopolled devices, in address order: the
    /// first that has data.
    fn autopoll_once(&mut self, adb: &mut AdbTransceiver) -> Option<Msg> {
        let addr = adb.pending_input_address()?;
        if self.autopoll_map & (1 << addr) == 0 {
            return None;
        }
        let cmd = addr << 4 | 0x0C;
        let data = adb.egret_command(cmd, &[])?;
        let n = data.len().min(8);
        let mut r = [0u8; MSG_LEN];
        r[0] = ADB_AUTOPOLL;
        r[1] = n as u8;
        r[2] = cmd;
        r[3..3 + n].copy_from_slice(&data[..n]);
        if adb.pending_input_address().is_some() {
            r[0] |= ADB_SRQ;
        }
        Some(r)
    }

    // ---- the floppy drives ----------------------------------------------

    /// The drive status in a reply (offsets 4-`$1F`): the drive-queue flag
    /// bytes at 6 (write-protect, disk in place, installed, sides), the
    /// format flags at `$A`, the drive kind at `$E`.
    fn fill_status(m: &mut Msg, drive: usize, disk: Option<&[u8]>, accessed: bool) {
        m[4..MSG_LEN].fill(0);
        m[6] = 0; // writable
        m[7] = match (disk.is_some(), accessed) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        };
        m[8] = 1; // installed
        m[9] = 0xFF; // two-sided drive
        if let Some(d) = disk {
            // The drive's size in blocks, twice: +$A is copied as a long into
            // the drive queue element's dQDrvSz (low word) and dQDrvSz2 (high
            // word); +$1A is the plain count, which the driver swaps for a
            // drive whose qType is 1. A wrong size here makes MountVol eject
            // the disk without reading it.
            let blocks = (d.len() / 512) as u32;
            m[0xA..0xC].copy_from_slice(&(blocks as u16).to_be_bytes());
            m[0xC..0xE].copy_from_slice(&((blocks >> 16) as u16).to_be_bytes());
            m[0x1A..0x1E].copy_from_slice(&blocks.to_be_bytes());
        }
        // Drive kind: a SuperDrive; the second drive is the external one.
        let info = u32::from(DRIVE_SUPERDRIVE) | if drive == 1 { 0x100 } else { 0 };
        m[0xE..0x12].copy_from_slice(&info.to_be_bytes());
    }

    fn floppy_message(
        &mut self,
        msg: &Msg,
        disks: &mut [&mut Option<Vec<u8>>; 2],
        ejected: &mut [&mut Option<Vec<u8>>; 2],
        mem: &mut dyn HostMemory,
        io: &mut FloppyIo,
    ) -> Msg {
        let mut r = *msg;
        let cmd = msg[0];
        let drive = msg[1];
        let slot = match drive {
            1 | 2 => Some(usize::from(drive) - 1),
            _ => None,
        };
        let err: i16 = match cmd {
            swim_cmd::INIT => {
                r[4..MSG_LEN].fill(0);
                r[5] = DRIVE_SUPERDRIVE;
                r[6] = DRIVE_SUPERDRIVE;
                NO_ERR
            }
            swim_cmd::SHUTDOWN
            | swim_cmd::SET_TAG_BUFFER
            | swim_cmd::CACHE_CONTROL
            | swim_cmd::TAG_BUFFER_CONTROL => NO_ERR,
            swim_cmd::START_POLL => {
                self.polling = true;
                NO_ERR
            }
            swim_cmd::STOP_POLL => {
                self.polling = false;
                NO_ERR
            }
            swim_cmd::STATUS => match slot {
                Some(i) => {
                    Self::fill_status(&mut r, i, disks[i].as_deref(), self.accessed[i]);
                    if disks[i].is_some() {
                        self.known[i] = true;
                    }
                    NO_ERR
                }
                None => NS_DRV_ERR,
            },
            swim_cmd::EJECT => match slot {
                Some(i) => {
                    if let Some(d) = disks[i].take() {
                        *ejected[i] = Some(d);
                    }
                    self.known[i] = false;
                    self.accessed[i] = false;
                    Self::fill_status(&mut r, i, None, false);
                    NO_ERR
                }
                None => NS_DRV_ERR,
            },
            swim_cmd::FORMAT | swim_cmd::FORMAT_VERIFY => match slot {
                Some(i) => match disks[i].as_mut() {
                    Some(d) => {
                        d.fill(0);
                        NO_ERR
                    }
                    None => OFF_LIN_ERR,
                },
                None => NS_DRV_ERR,
            },
            swim_cmd::READ | swim_cmd::READ_VERIFY | swim_cmd::WRITE => match slot {
                Some(i) => {
                    let buf = u32::from_be_bytes([msg[4], msg[5], msg[6], msg[7]]);
                    let first = u32::from_be_bytes([msg[8], msg[9], msg[10], msg[11]]) as usize;
                    let count = u32::from_be_bytes([msg[12], msg[13], msg[14], msg[15]]) as usize;
                    match disks[i].as_mut() {
                        None => OFF_LIN_ERR,
                        Some(d) if (first + count) * 512 > d.len() => SECT_NF_ERR,
                        Some(d) => {
                            let range = first * 512..(first + count) * 512;
                            if cmd == swim_cmd::WRITE {
                                for (k, b) in d[range].iter_mut().enumerate() {
                                    *b = mem.read8(buf.wrapping_add(k as u32));
                                }
                                io.sectors[i][1] += count as u64;
                            } else {
                                for (k, b) in d[range].iter().enumerate() {
                                    mem.write8(buf.wrapping_add(k as u32), *b);
                                }
                                io.sectors[i][0] += count as u64;
                            }
                            self.accessed[i] = true;
                            NO_ERR
                        }
                    }
                }
                None => NS_DRV_ERR,
            },
            _ => PARAM_ERR,
        };
        r[2..4].copy_from_slice(&err.to_be_bytes());
        if self.swim_log.len() >= 64 {
            self.swim_log.remove(0);
        }
        self.swim_log.push((cmd, drive, err));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);
    impl HostMemory for Mem {
        fn read8(&mut self, a: u32) -> u8 {
            self.0[a as usize]
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.0[a as usize] = v;
        }
    }

    /// Write `bytes` at `a` through the host registers.
    fn poke(i: &mut Iop, a: u16, bytes: &[u8]) {
        i.write(1, (a >> 8) as u8);
        i.write(2, a as u8);
        for &b in bytes {
            i.write(8, b);
        }
    }

    fn peek(i: &mut Iop, a: u16, n: usize) -> Vec<u8> {
        i.write(1, (a >> 8) as u8);
        i.write(2, a as u8);
        (0..n).map(|_| i.read(8)).collect()
    }

    /// The ROM's start-up: load, verify, start, wait for `$FF` at `$031F`.
    fn started() -> Iop {
        let mut i = Iop::new();
        i.write(4, 0x32);
        poke(&mut i, 0x7FEE, &[0xA9, 0x81, 0x8D]);
        poke(&mut i, ALIVE, &[0]);
        i.write(4, 0x36);
        i
    }

    /// Send `msg` on `chan` as the ROM's `IOPMsgRequest` does.
    fn send(i: &mut Iop, chan: u8, msg: &[u8]) {
        poke(i, 0x0200 + 32 * u16::from(chan), msg);
        poke(i, 0x0200 + u16::from(chan), &[NEW]);
        i.write(4, 0x0E);
    }

    #[test]
    fn firmware_loads_through_the_data_port_and_reads_back() {
        let mut i = Iop::new();
        i.write(4, 0x32);
        poke(&mut i, 0x7FEE, &[0xA9, 0x81, 0x8D]);
        assert_eq!(i.ram_byte(0x7FEE), 0xA9);
        assert_eq!(i.ram_byte(0x7FF0), 0x8D);
        assert_eq!(peek(&mut i, 0x7FEE, 3), [0xA9, 0x81, 0x8D]);
        assert_eq!((i.read(1), i.read(2)), (0x7F, 0xF1), "the address advanced");
        assert!(!i.running());
        i.write(4, 0x36);
        assert!(i.running());
    }

    #[test]
    fn a_started_iop_says_it_is_alive_and_serves_seven_channels() {
        let mut i = started();
        assert_eq!(peek(&mut i, ALIVE, 1), [0xFF]);
        assert_eq!(peek(&mut i, 0x0200, 1), [MAX_CHAN]);
        assert_eq!(peek(&mut i, 0x0300, 1), [MAX_CHAN]);
        // Without auto-increment the address stays.
        i.write(4, 0x34);
        poke(&mut i, 0x0400, &[1, 2]);
        assert_eq!(i.ram_byte(0x0400), 2);
        // The patch handshake: the firmware answers the host's 1.
        i.write(4, 0x36);
        poke(&mut i, PATCH, &[1]);
        assert_ne!(peek(&mut i, PATCH, 1), [1]);
    }

    #[test]
    fn a_host_message_is_answered_with_int0_and_the_host_clears_it() {
        let mut i = started();
        send(&mut i, 4, &[9, 8, 7]);
        assert!(i.take_kick());
        let sends = i.take_sends();
        assert_eq!(sends.len(), 1);
        assert_eq!((sends[0].0, &sends[0].1[..3]), (4, &[9u8, 8, 7][..]));
        assert_eq!(peek(&mut i, 0x0204, 1), [RECEIVED]);
        i.complete_send(4, &[1, 2, 3]);
        assert!(i.irq() && i.take_new_interrupt());
        assert_eq!(i.control() & CTRL_INT0, CTRL_INT0);
        assert_eq!(peek(&mut i, 0x0204, 1), [COMPLETE]);
        assert_eq!(peek(&mut i, 0x0280, 3), [1, 2, 3]);
        i.write(4, 0x16);
        assert!(!i.irq());
        assert_eq!(i.control(), 0x06);
    }

    #[test]
    fn iop_messages_wait_for_the_host_to_answer_the_one_before() {
        let mut i = started();
        i.post(3, &[0x40, 2, 0x2C, 5, 6]);
        i.post(3, &[0x40, 2, 0x3C, 7, 8]);
        assert_eq!(i.control() & CTRL_INT1, CTRL_INT1);
        assert_eq!(peek(&mut i, 0x0303, 1), [NEW]);
        assert_eq!(peek(&mut i, 0x0360, 3), [0x40, 2, 0x2C]);
        assert!(!i.channel_free(3));
        i.write(4, 0x26);
        // The host takes it and answers.
        poke(&mut i, 0x0303, &[COMPLETE]);
        i.write(4, 0x0E);
        let answers = i.take_replies();
        assert_eq!(answers.len(), 1);
        assert_eq!(peek(&mut i, 0x0360, 3), [0x40, 2, 0x3C], "the second went");
        assert_eq!(peek(&mut i, 0x0303, 1), [NEW]);
    }

    fn adb() -> AdbTransceiver {
        AdbTransceiver::new()
    }

    #[test]
    fn adb_commands_go_to_the_devices_and_results_come_back_on_channel_3() {
        let mut i = started();
        let mut fw = SwimIop::new();
        let mut a = adb();
        let mut mem = Mem(vec![0; 16]);
        let (mut f1, mut f2, mut e1, mut e2) = (None, None, None, None);
        // Talk register 3 of the keyboard (address 2) answers its handler ID.
        send(&mut i, ADB_CHAN, &[ADB_EXPLICIT, 0, 0x2F]);
        fw.service(
            &mut i,
            &mut a,
            [&mut f1, &mut f2],
            [&mut e1, &mut e2],
            &mut mem,
        );
        assert_eq!(peek(&mut i, 0x0203, 1), [COMPLETE]);
        let r = peek(&mut i, 0x0360, 5);
        assert_eq!(peek(&mut i, 0x0303, 1), [NEW]);
        assert_eq!((r[0] & ADB_EXPLICIT, r[1], r[2]), (ADB_EXPLICIT, 2, 0x2F));
        // Talk register 3 of address 7, where nothing answers: a timeout.
        i.write(4, 0x36);
        poke(&mut i, 0x0303, &[COMPLETE]);
        send(&mut i, ADB_CHAN, &[ADB_EXPLICIT, 0, 0x7F]);
        fw.service(
            &mut i,
            &mut a,
            [&mut f1, &mut f2],
            [&mut e1, &mut e2],
            &mut mem,
        );
        let r = peek(&mut i, 0x0360, 3);
        assert_eq!(r[0] & ADB_TIMEOUT, ADB_TIMEOUT);
        assert_eq!(r[1], 0);
    }

    #[test]
    fn autopolling_sends_key_presses_for_the_devices_in_the_map() {
        let mut i = started();
        let mut fw = SwimIop::new();
        let mut a = adb();
        let mut mem = Mem(vec![0; 16]);
        let (mut f1, mut f2, mut e1, mut e2) = (None, None, None, None);
        // Autopoll addresses 2 and 3.
        send(&mut i, ADB_CHAN, &[0x60, 2, 0, 0x00, 0x0C]);
        fw.service(
            &mut i,
            &mut a,
            [&mut f1, &mut f2],
            [&mut e1, &mut e2],
            &mut mem,
        );
        assert!(fw.autopoll);
        assert_eq!(fw.autopoll_map, 0x000C);
        fw.tick(&mut i, &mut a, [&None, &None]);
        assert_eq!(peek(&mut i, 0x0303, 1), [IDLE], "nothing to say");
        a.key_event(0x00, true);
        fw.tick(&mut i, &mut a, [&None, &None]);
        assert_eq!(peek(&mut i, 0x0303, 1), [NEW]);
        let r = peek(&mut i, 0x0360, 4);
        assert_eq!((r[0] & ADB_AUTOPOLL, r[2]), (ADB_AUTOPOLL, 0x2C));
        assert_eq!(r[3], 0x00, "key A down");
    }

    #[test]
    fn the_floppy_channel_reports_drives_reads_writes_and_ejects() {
        let mut i = started();
        let mut fw = SwimIop::new();
        let mut a = adb();
        let mut mem = Mem(vec![0; 0x2000]);
        let mut disk = vec![0u8; 1600 * 512];
        disk[512..1024].fill(0x5A);
        let (mut f1, mut f2, mut e1, mut e2) = (Some(disk), None, None, None);
        let mut run =
            |i: &mut Iop, fw: &mut SwimIop, f1: &mut Option<Vec<u8>>, e1: &mut Option<Vec<u8>>| {
                fw.service(i, &mut a, [f1, &mut f2], [e1, &mut e2], &mut mem)
            };
        send(&mut i, SWIM_CHAN, &[swim_cmd::INIT]);
        run(&mut i, &mut fw, &mut f1, &mut e1);
        assert_eq!(
            peek(&mut i, 0x0244, 4),
            [0, DRIVE_SUPERDRIVE, DRIVE_SUPERDRIVE, 0]
        );
        // Polling on: the disk in drive 1 is announced.
        send(&mut i, SWIM_CHAN, &[swim_cmd::START_POLL]);
        run(&mut i, &mut fw, &mut f1, &mut e1);
        fw.tick(&mut i, &mut adb(), [&f1, &None]);
        let m = peek(&mut i, 0x0340, 10);
        assert_eq!((m[0], m[1], m[7], m[8]), (swim_cmd::DISK_INSERTED, 1, 1, 1));
        // Read block 1 into host memory at $100.
        let mut cmd = vec![swim_cmd::READ, 1, 0, 0];
        cmd.extend_from_slice(&0x100u32.to_be_bytes());
        cmd.extend_from_slice(&1u32.to_be_bytes());
        cmd.extend_from_slice(&1u32.to_be_bytes());
        send(&mut i, SWIM_CHAN, &cmd);
        let io = run(&mut i, &mut fw, &mut f1, &mut e1);
        assert_eq!(io.sectors[0], [1, 0]);
        assert_eq!(peek(&mut i, 0x0242, 2), [0, 0], "no error");
        // Eject: the disk comes out for write-back.
        send(&mut i, SWIM_CHAN, &[swim_cmd::EJECT, 1]);
        run(&mut i, &mut fw, &mut f1, &mut e1);
        assert!(f1.is_none() && e1.is_some());
        assert_eq!(peek(&mut i, 0x0247, 1), [0], "no disk in place");
        // A read now: offline.
        send(&mut i, SWIM_CHAN, &cmd);
        run(&mut i, &mut fw, &mut f1, &mut e1);
        assert_eq!(peek(&mut i, 0x0242, 2), OFF_LIN_ERR.to_be_bytes());
        assert_eq!(mem.0[0x100..0x300], [0x5A; 0x200], "block 1 in host memory");
    }

    /// The IOP Manager moves messages with long moves: the byte-wide chip
    /// sees four accesses at +8 to +$B, all of them the data register.
    #[test]
    fn the_data_register_answers_at_all_four_bytes_of_its_long_word() {
        let mut i = started();
        i.write(1, 0x02);
        i.write(2, 0x60);
        for (k, b) in [0x60u8, 0x02, 0x00, 0x00, 0x0C].iter().enumerate() {
            i.write(8 + (k as u8 & 3), *b);
        }
        assert_eq!(peek(&mut i, 0x0260, 5), [0x60, 0x02, 0x00, 0x00, 0x0C]);
        i.write(1, 0x02);
        i.write(2, 0x60);
        let got: Vec<u8> = (0..4).map(|k| i.read(8 + k)).collect();
        assert_eq!(got, [0x60, 0x02, 0x00, 0x00]);
        assert!(i.misses.is_empty(), "{:?}", i.misses);
    }

    /// A disk going in: message 1 on the floppy channel (the ROM's handler
    /// posts a disk-inserted event for it; 2 would have it ejected), with the
    /// drive's flags at +6 and its size in blocks at +$A (dQDrvSz, dQDrvSz2)
    /// and at +$1A.
    #[test]
    fn a_disk_going_in_is_message_1_with_the_drive_size_in_blocks() {
        let mut i = started();
        let mut fw = SwimIop::new();
        let mut a = adb();
        let mut mem = Mem(vec![0; 0x100]);
        let (mut f1, mut f2) = (None, Some(vec![0u8; 2880 * 512]));
        let (mut e1, mut e2) = (None, None);
        send(&mut i, SWIM_CHAN, &[swim_cmd::START_POLL]);
        fw.service(
            &mut i,
            &mut a,
            [&mut f1, &mut f2],
            [&mut e1, &mut e2],
            &mut mem,
        );
        fw.tick(&mut i, &mut a, [&f1, &f2]);
        let m = peek(&mut i, 0x0340, 0x20);
        assert_eq!(swim_cmd::DISK_INSERTED, 1);
        assert_eq!((m[0], m[1]), (1, 2), "drive 2");
        assert_eq!(
            (m[6], m[7], m[8]),
            (0, 1, 1),
            "writable, in place, installed"
        );
        assert_eq!(
            m[0xA..0xE],
            [0x0B, 0x40, 0, 0],
            "2880 blocks: dQDrvSz, dQDrvSz2"
        );
        assert_eq!(m[0x1A..0x1E], 2880u32.to_be_bytes());
        // Announced once: nothing new until the disk leaves and comes back.
        i.write(1, 0x03);
        i.write(2, 0x02);
        i.write(8, COMPLETE);
        fw.service(
            &mut i,
            &mut a,
            [&mut f1, &mut f2],
            [&mut e1, &mut e2],
            &mut mem,
        );
        fw.tick(&mut i, &mut a, [&f1, &f2]);
        assert_eq!(peek(&mut i, 0x0302, 1), [IDLE]);
    }
}
