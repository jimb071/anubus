//! MESH, the SCSI controller cell of Heathrow (`mesh@10000`, interrupt 12,
//! DBDMA channel at `+0x8000` with interrupt 0).
//!
//! The initiator side as the Mac OS SCSI Manager drives it: arbitration
//! (always won, nobody else arbitrates), selection (a time-out exception
//! when no target answers), then one sequence command per bus phase with
//! a byte count; the bytes go through the 16-byte FIFO or, with the DMA
//! bit of the command, through the cell's DBDMA channel. The targets are
//! the disks and CD-ROM drives of [`crate::Ncr5380`], run a whole
//! command at a time through its `host_*` calls; MESH walks them through
//! the phases (MESSAGE OUT when selected with ATN, COMMAND, DATA IN or
//! OUT, STATUS, MESSAGE IN, bus free). Not modelled: reselection and
//! disconnects, synchronous transfers (the register latches), parity,
//! target mode, losing arbitration.
//!
//! Registers, 16 bytes apart: 0 count low, 1 count high, 2 FIFO,
//! 3 sequence, 4 bus status 0, 5 bus status 1, 6 FIFO count, 7 exception,
//! 8 error, 9 interrupt mask, 10 interrupt, 11 source ID, 12 destination
//! ID, 13 sync parameters, 14 MESH ID, 15 selection time-out.

use crate::dbdma::DmaDevice;
use crate::{HostXfer, Ncr5380};
use std::collections::VecDeque;

/// Sequence register commands (low nibble) and flags.
pub mod seq {
    pub const ARBITRATE: u8 = 1;
    pub const SELECT: u8 = 2;
    pub const COMMAND: u8 = 3;
    pub const STATUS: u8 = 4;
    pub const DATA_OUT: u8 = 5;
    pub const DATA_IN: u8 = 6;
    pub const MSG_OUT: u8 = 7;
    pub const MSG_IN: u8 = 8;
    pub const BUS_FREE: u8 = 9;
    pub const ENABLE_PARITY: u8 = 0xA;
    pub const DISABLE_PARITY: u8 = 0xB;
    pub const ENABLE_RESELECT: u8 = 0xC;
    pub const DISABLE_RESELECT: u8 = 0xD;
    pub const RESET_MESH: u8 = 0xE;
    pub const FLUSH_FIFO: u8 = 0xF;
    /// The bytes of this phase go through the DBDMA channel.
    pub const DMA: u8 = 0x80;
    /// Assert ATN (a selection with ATN is followed by MESSAGE OUT).
    pub const ATN: u8 = 0x20;
}

/// Interrupt register bits.
pub const INT_CMD_DONE: u8 = 0x01;
pub const INT_EXCEPTION: u8 = 0x02;
pub const INT_ERROR: u8 = 0x04;
/// Exception register bits.
pub const EXC_SEL_TIMEOUT: u8 = 0x01;
pub const EXC_PHASE_MISMATCH: u8 = 0x02;
/// Bus status 0: REQ and the phase lines MSG, C/D, I/O.
pub const BS0_REQ: u8 = 0x20;
pub const BS0_ATN: u8 = 0x08;
/// Bus status 1: BSY and SEL.
pub const BS1_BSY: u8 = 0x40;
pub const BS1_SEL: u8 = 0x20;
/// The cell's bits of its DBDMA channel's status, all active low.
const DMA_NO_ERROR: u8 = 0x80;
const DMA_NO_EXCEPTION: u8 = 0x40;
const DMA_NO_INTERRUPT: u8 = 0x20;
/// The chip revision the ID register reports (Heathrow's cell).
pub const MESH_ID: u8 = 0xE4;
/// Device cycles (7.8 MHz) a selection waits before it times out. The real
/// time-out is 250 ms; nothing is gained by waiting that long.
const SELECT_CYCLES: i32 = 20_000;
/// Device cycles a successful selection takes.
const SELECT_OK_CYCLES: i32 = 200;
const FIFO_SIZE: usize = 16;

/// A SCSI bus phase, as its MSG, C/D, I/O lines (bus status 0 bits 2-0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Phase {
    DataOut = 0,
    DataIn = 1,
    Command = 2,
    Status = 3,
    MsgOut = 6,
    MsgIn = 7,
}

impl Phase {
    fn of(command: u8) -> Option<Phase> {
        Some(match command & 15 {
            seq::COMMAND => Phase::Command,
            seq::STATUS => Phase::Status,
            seq::DATA_OUT => Phase::DataOut,
            seq::DATA_IN => Phase::DataIn,
            seq::MSG_OUT => Phase::MsgOut,
            seq::MSG_IN => Phase::MsgIn,
            _ => return None,
        })
    }

    fn input(self) -> bool {
        self as u8 & 1 != 0
    }
}

/// The target the bus is connected to and where its command stands.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Connection {
    id: u8,
    phase: Phase,
    /// Bytes taken in the current output phase (message, command, data).
    taken: Vec<u8>,
    /// Bytes still to hand over in the current input phase.
    give: VecDeque<u8>,
    /// Bytes the target wants in DATA OUT.
    want: usize,
    status: u8,
    /// The last message byte has been handed over: the target lets go of
    /// the bus when the phase command ends.
    leaving: bool,
}

/// A phase command in progress: the phase and whether it uses DMA.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Transfer {
    phase: Phase,
    dma: bool,
    /// Bytes left of the count the command started with.
    left: u32,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Mesh {
    count: u16,
    sequence: u8,
    exception: u8,
    error: u8,
    int_mask: u8,
    interrupt: u8,
    source_id: u8,
    dest_id: u8,
    sync: u8,
    sel_timeout: u8,
    fifo: VecDeque<u8>,
    /// A selection in flight: cycles until it resolves.
    selecting: Option<i32>,
    conn: Option<Connection>,
    xfer: Option<Transfer>,
    /// The last DMA transfer has ended (for the DBDMA channel).
    dma_ended: bool,
    /// A phase just ended: the next read of bus status 0 shows REQ low.
    req_gap: bool,
    /// An input phase just ended: MESH holds ACK on its last byte, so the
    /// target keeps REQ low until the next sequence command.
    #[serde(default)]
    ack_held: bool,
    /// Sequence commands given (diagnostics).
    pub commands: u64,
    /// Selections that timed out, by destination ID (diagnostics).
    pub timeouts: [u32; 8],
    /// SCSI commands run, by target ID (diagnostics).
    pub scsi_commands: [u32; 8],
    /// Register writes: (register, value), the last 400 (diagnostics).
    #[serde(skip)]
    pub log: Vec<(u8, u8)>,
    /// Log register reads as well (register | 0x80).
    #[serde(skip)]
    pub trace_reads: bool,
}

/// The length of a command descriptor block from its first byte.
fn cdb_len(op: u8) -> usize {
    match op >> 5 {
        0 => 6,
        1 | 2 => 10,
        5 => 12,
        _ => 10,
    }
}

impl Mesh {
    pub fn new() -> Mesh {
        Mesh {
            sync: 2,
            ..Mesh::default()
        }
    }

    /// How many register accesses the log keeps: the last 400, or with
    /// reads traced the last 100,000.
    fn log_limit(&self) -> usize {
        if self.trace_reads {
            100_000
        } else {
            400
        }
    }

    /// The interrupt line (Heathrow interrupt 12).
    pub fn irq(&self) -> bool {
        self.interrupt & self.int_mask != 0
    }

    /// True while a target is connected.
    pub fn connected(&self) -> bool {
        self.conn.is_some()
    }

    fn count(&self) -> u32 {
        match self.count {
            0 => 0x1_0000,
            n => u32::from(n),
        }
    }

    pub fn read(&mut self, reg: u8, targets: &mut Ncr5380) -> u8 {
        let v = self.read_reg(reg, targets);
        if self.trace_reads {
            if self.log.len() >= self.log_limit() {
                self.log.drain(..self.log_limit() / 2);
            }
            self.log.push((0x80 | (reg & 15), v));
        }
        v
    }

    fn read_reg(&mut self, reg: u8, targets: &mut Ncr5380) -> u8 {
        match reg & 15 {
            0 => self.count as u8,
            1 => (self.count >> 8) as u8,
            2 => {
                let v = self.fifo.pop_front().unwrap_or(0);
                self.pump(targets);
                v
            }
            3 => self.sequence,
            // The phase lines, with REQ while a target is connected. Right
            // after a phase ends REQ is low for a moment (the target has
            // seen ACK and not yet asked for the next byte): the Mac OS
            // driver waits for that gap before it starts the next phase,
            // so the first read after a completed phase shows it. After an
            // input phase the gap lasts until the next sequence command
            // (ACK is held on the last byte): the Beige G3's ROM driver
            // reads the phase once in its interrupt routine, then waits
            // for REQ to be low before it starts MESSAGE IN.
            4 => {
                let gap = std::mem::take(&mut self.req_gap) || self.ack_held;
                self.conn.as_ref().map_or(0, |c| {
                    if gap {
                        c.phase as u8
                    } else {
                        BS0_REQ | c.phase as u8
                    }
                })
            }
            5 => {
                let mut v = 0;
                if self.conn.is_some() {
                    v |= BS1_BSY;
                }
                if self.selecting.is_some() {
                    v |= BS1_SEL;
                }
                v
            }
            6 => self.fifo.len() as u8,
            7 => self.exception,
            8 => self.error,
            9 => self.int_mask,
            10 => self.interrupt,
            11 => self.source_id,
            12 => self.dest_id,
            13 => self.sync,
            14 => MESH_ID,
            _ => self.sel_timeout,
        }
    }

    pub fn write(&mut self, reg: u8, v: u8, targets: &mut Ncr5380) {
        if self.log.len() >= self.log_limit() {
            self.log.drain(..self.log_limit() / 2);
        }
        self.log.push((reg & 15, v));
        match reg & 15 {
            0 => self.count = self.count & 0xFF00 | u16::from(v),
            1 => self.count = self.count & 0x00FF | u16::from(v) << 8,
            2 => {
                if self.fifo.len() < FIFO_SIZE {
                    self.fifo.push_back(v);
                }
                self.pump(targets);
            }
            3 => self.command(v, targets),
            9 => self.int_mask = v & 7,
            // Writing ones acknowledges; the exception and error registers
            // clear with their interrupt bits.
            10 => {
                self.interrupt &= !v;
                if v & INT_EXCEPTION != 0 {
                    self.exception = 0;
                }
                if v & INT_ERROR != 0 {
                    self.error = 0;
                }
            }
            11 => self.source_id = v & 7,
            12 => self.dest_id = v & 7,
            13 => self.sync = v,
            15 => self.sel_timeout = v,
            _ => {}
        }
    }

    fn command(&mut self, v: u8, targets: &mut Ncr5380) {
        self.sequence = v;
        self.commands += 1;
        // A new command lets go of ACK.
        self.ack_held = false;
        match v & 15 {
            seq::RESET_MESH => {
                let keep = (self.commands, self.timeouts, self.scsi_commands);
                let log = std::mem::take(&mut self.log);
                let trace_reads = self.trace_reads;
                *self = Mesh::new();
                self.trace_reads = trace_reads;
                (self.commands, self.timeouts, self.scsi_commands) = keep;
                self.log = log;
                self.interrupt = INT_CMD_DONE;
            }
            // Nobody else is on the bus: arbitration is won.
            seq::ARBITRATE => {
                self.selecting = None;
                self.interrupt |= INT_CMD_DONE;
            }
            seq::SELECT => {
                let there = targets.has_target(self.dest_id);
                self.selecting = Some(if there {
                    SELECT_OK_CYCLES
                } else {
                    SELECT_CYCLES
                });
            }
            // "Expect bus free": done when the target has let go (it does
            // after its last message byte); a target that is still there,
            // asking for its next phase, makes it a phase mismatch. The
            // Mac OS driver issues this after every phase in asynchronous
            // mode and takes the mismatch as "the next phase is here".
            seq::BUS_FREE => {
                self.xfer = None;
                if self.conn.is_some() {
                    self.mismatch();
                } else {
                    self.interrupt |= INT_CMD_DONE;
                }
            }
            seq::FLUSH_FIFO => self.fifo.clear(),
            // Parity and reselection switches: nothing to do.
            seq::ENABLE_PARITY
            | seq::DISABLE_PARITY
            | seq::ENABLE_RESELECT
            | seq::DISABLE_RESELECT => {}
            _ => {
                let Some(phase) = Phase::of(v) else {
                    return;
                };
                match self.conn.as_ref().map(|c| c.phase) {
                    Some(p) if p == phase => {
                        self.xfer = Some(Transfer {
                            phase,
                            dma: v & seq::DMA != 0,
                            left: self.count(),
                        });
                        self.dma_ended = false;
                        self.pump(targets);
                    }
                    // Not the phase the target is in (or nothing is
                    // connected): the command ends with an exception.
                    _ => self.mismatch(),
                }
            }
        }
    }

    fn mismatch(&mut self) {
        self.xfer = None;
        self.dma_ended = true;
        self.exception |= EXC_PHASE_MISMATCH;
        self.interrupt |= INT_EXCEPTION;
    }

    /// Advance time by `cycles` device cycles.
    /// True while a selection is timed (see `G3Bus::timing_busy`).
    pub fn selecting(&self) -> bool {
        self.selecting.is_some()
    }

    pub fn advance(&mut self, cycles: u32, targets: &mut Ncr5380) {
        let Some(left) = self.selecting else {
            return;
        };
        let left = left - cycles as i32;
        if left > 0 {
            self.selecting = Some(left);
            return;
        }
        self.selecting = None;
        let id = self.dest_id & 7;
        if targets.has_target(id) {
            self.conn = Some(Connection {
                id,
                phase: if self.sequence & seq::ATN != 0 {
                    Phase::MsgOut
                } else {
                    Phase::Command
                },
                taken: Vec::new(),
                give: VecDeque::new(),
                want: 0,
                status: 0,
                leaving: false,
            });
            self.req_gap = false;
            self.interrupt |= INT_CMD_DONE;
        } else {
            self.timeouts[usize::from(id)] += 1;
            self.exception |= EXC_SEL_TIMEOUT;
            self.interrupt |= INT_EXCEPTION;
        }
    }

    /// One byte from the initiator to the target in the current phase;
    /// false when the target does not want it (the phase has changed).
    fn target_takes(&mut self, b: u8, targets: &mut Ncr5380) -> bool {
        let Some(c) = self.conn.as_mut() else {
            return false;
        };
        match c.phase {
            Phase::MsgOut => {
                // IDENTIFY (and anything sent with it); the command follows
                // when the initiator stops sending message bytes, which the
                // target sees as the end of this phase command.
                c.taken.push(b);
                true
            }
            Phase::Command => {
                c.taken.push(b);
                if c.taken.len() >= cdb_len(c.taken[0]) {
                    let cdb = std::mem::take(&mut c.taken);
                    self.scsi_commands[usize::from(c.id)] += 1;
                    match targets.host_begin(c.id, &cdb) {
                        Some(HostXfer::In(data)) => {
                            c.give = data.into();
                            c.phase = Phase::DataIn;
                        }
                        Some(HostXfer::Out(n)) if n > 0 => {
                            c.want = n;
                            c.phase = Phase::DataOut;
                        }
                        _ => Self::to_status(c, targets),
                    }
                    if c.phase == Phase::DataIn && c.give.is_empty() {
                        Self::to_status(c, targets);
                    }
                }
                true
            }
            Phase::DataOut => {
                c.taken.push(b);
                if c.taken.len() >= c.want {
                    let data = std::mem::take(&mut c.taken);
                    targets.host_supply(&data);
                    Self::to_status(c, targets);
                }
                true
            }
            _ => false,
        }
    }

    fn to_status(c: &mut Connection, targets: &mut Ncr5380) {
        c.status = targets.host_status();
        c.give = VecDeque::from([c.status]);
        c.phase = Phase::Status;
    }

    /// One byte from the target in the current input phase.
    fn target_gives(&mut self) -> Option<u8> {
        let c = self.conn.as_mut()?;
        let b = c.give.pop_front()?;
        if c.give.is_empty() {
            match c.phase {
                Phase::DataIn => {
                    c.give = VecDeque::from([c.status]);
                    c.phase = Phase::Status;
                }
                Phase::Status => {
                    // COMMAND COMPLETE.
                    c.give = VecDeque::from([0]);
                    c.phase = Phase::MsgIn;
                }
                // After its last message the target lets go of the bus.
                _ => c.leaving = true,
            }
        }
        Some(b)
    }

    /// Move bytes of the phase command in progress between the FIFO and
    /// the target, as far as they go.
    fn pump(&mut self, targets: &mut Ncr5380) {
        let Some(mut x) = self.xfer else {
            return;
        };
        if x.dma {
            return;
        }
        while x.left > 0 {
            let phase = self.conn.as_ref().map(|c| c.phase);
            if phase != Some(x.phase) {
                break;
            }
            if x.phase.input() {
                if self.fifo.len() >= FIFO_SIZE {
                    break;
                }
                let Some(b) = self.target_gives() else {
                    break;
                };
                self.fifo.push_back(b);
            } else {
                let Some(b) = self.fifo.pop_front() else {
                    break;
                };
                self.target_takes(b, targets);
            }
            x.left -= 1;
        }
        self.settle(x, targets);
    }

    /// After bytes moved: the count register, and the end of the command
    /// (done when the count is used up, a phase mismatch when the target
    /// changed phase first).
    fn settle(&mut self, x: Transfer, targets: &mut Ncr5380) {
        self.count = x.left as u16;
        if x.left == 0 {
            self.xfer = None;
            self.dma_ended = true;
            self.req_gap = true;
            self.ack_held = x.phase.input();
            if x.phase == Phase::MsgOut {
                // The message is out: the command phase follows.
                if let Some(c) = self.conn.as_mut() {
                    c.taken.clear();
                    c.phase = Phase::Command;
                }
            }
            if self.conn.as_ref().is_some_and(|c| c.leaving) {
                self.conn = None;
            }
            self.interrupt |= INT_CMD_DONE;
            return;
        }
        let phase = self.conn.as_ref().map(|c| c.phase);
        if phase != Some(x.phase) {
            // An input phase that ended early still has its bytes in the
            // FIFO for the host to read.
            self.mismatch();
            return;
        }
        self.xfer = Some(x);
        let _ = targets;
    }

    /// The cell together with its targets, as the DBDMA channel sees it.
    pub fn dma<'a>(&'a mut self, targets: &'a mut Ncr5380) -> MeshDma<'a> {
        MeshDma {
            mesh: self,
            targets,
        }
    }
}

/// MESH as a DBDMA device (the data phases with the DMA bit).
pub struct MeshDma<'a> {
    mesh: &'a mut Mesh,
    targets: &'a mut Ncr5380,
}

impl DmaDevice for MeshDma<'_> {
    fn dma_read(&mut self, buf: &mut [u8]) -> usize {
        let Some(mut x) = self.mesh.xfer.filter(|x| x.dma && x.phase.input()) else {
            return 0;
        };
        let mut n = 0;
        while n < buf.len() && x.left > 0 {
            if self.mesh.conn.as_ref().map(|c| c.phase) != Some(x.phase) {
                break;
            }
            let Some(b) = self.mesh.target_gives() else {
                break;
            };
            buf[n] = b;
            n += 1;
            x.left -= 1;
        }
        self.mesh.settle(x, self.targets);
        n
    }

    fn dma_write(&mut self, buf: &[u8]) -> usize {
        let Some(mut x) = self.mesh.xfer.filter(|x| x.dma && !x.phase.input()) else {
            return 0;
        };
        let mut n = 0;
        while n < buf.len() && x.left > 0 {
            if self.mesh.conn.as_ref().map(|c| c.phase) != Some(x.phase) {
                break;
            }
            self.mesh.target_takes(buf[n], self.targets);
            n += 1;
            x.left -= 1;
        }
        self.mesh.settle(x, self.targets);
        n
    }

    fn dma_done(&self) -> bool {
        self.mesh.dma_ended
    }

    fn dma_start(&mut self) {
        self.mesh.dma_ended = false;
    }

    /// Mac OS X's driver leaves a whole SCSI command to the channel, which
    /// waits while bit 5 is set and leaves for the program's error exit
    /// unless bits 7 and 6 are both set. What the driver expects at each
    /// step gives their meaning: no error, no exception, no interrupt.
    fn dma_status(&self) -> u8 {
        let clear = |bit: u8, held: bool| if held { 0 } else { bit };
        clear(DMA_NO_ERROR, self.mesh.interrupt & INT_ERROR != 0)
            | clear(DMA_NO_EXCEPTION, self.mesh.interrupt & INT_EXCEPTION != 0)
            | clear(DMA_NO_INTERRUPT, self.mesh.interrupt != 0)
    }

    /// The channel can store to the cell's own registers, by their bus
    /// addresses (at 0x10000 of Heathrow and Paddington, 0x18000 of Grand
    /// Central).
    fn quad_write(&mut self, address: u32, len: usize, value: u32) -> bool {
        let ours = len == 1 && address & 0x1_7F0F == 0x1_0000;
        if ours {
            self.mesh
                .write((address >> 4) as u8, value as u8, self.targets);
        }
        ours
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way Mac OS X's AppleMesh runs a command: the channel's program
    /// selects the target, waits for each step's interrupt, sends the
    /// message and the command and leaves for its error exit (which opens
    /// the interrupt mask) on an exception.
    fn channel_command(id: u8) -> (Mesh, crate::dbdma::Channel, Vec<u8>) {
        use crate::dbdma::{reg, status, Channel};
        let (mut t, _) = disk();
        let (mut m, mut ch, mut mem) = (Mesh::new(), Channel::new(), vec![0u8; 0x2000]);
        const CELL: u32 = 0x8081_0000;
        const STORE: u16 = 0x4600;
        const WAIT: u16 = 1;
        const TO_ERROR: u16 = 2 << 2;
        let mut at = 0;
        let mut desc = |op: u16, n: u16, address: u32, dep: u32| {
            mem[at..at + 2].copy_from_slice(&n.to_le_bytes());
            mem[at + 2..at + 4].copy_from_slice(&op.to_le_bytes());
            mem[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
            mem[at + 8..at + 12].copy_from_slice(&dep.to_le_bytes());
            at += 16;
        };
        let register = |r: u32| CELL + r * 16;
        // The error exit at 0: open the mask and stop.
        desc(STORE, 1, register(9), 7);
        desc(0x7000, 0, 0, 0);
        // At 0x20: SELECT with ATN, and wait.
        desc(STORE, 1, register(3), 0x22);
        desc(0x6000 | WAIT | TO_ERROR, 0, 0, 0);
        desc(STORE, 1, register(10), 1);
        // MESSAGE OUT of one byte, COMMAND of six, by DMA.
        for (phase, n, from) in [(0x87, 1u16, 0x1000), (0x83, 6, 0x1010)] {
            desc(STORE, 1, register(0), u32::from(n));
            desc(STORE, 1, register(3), phase);
            desc(0x1000 | WAIT | TO_ERROR, n, from, 0);
            desc(STORE, 1, register(10), 1);
        }
        desc(0x7000, 0, 0, 0);
        mem[0x1000] = 0x80;
        // READ(6) of block 1.
        mem[0x1010..0x1016].copy_from_slice(&[8, 0, 0, 1, 1, 0]);
        m.write(12, id, &mut t);
        for (r, v) in [
            (reg::WAIT_SELECT, 0x0020_0020),
            (reg::BRANCH_SELECT, 0x00C0_00C0),
            (reg::COMMAND_PTR_LO, 0x20),
            (reg::CONTROL, status::RUN << 16 | status::RUN),
        ] {
            ch.write(r, v, &mut mem, &mut m.dma(&mut t));
        }
        ch.run(&mut mem, &mut m.dma(&mut t));
        assert!(ch.running(), "waits for the selection");
        assert_eq!(m.commands, 1, "SELECT is given once");
        for _ in 0..1000 {
            m.advance(100, &mut t);
            ch.run(&mut mem, &mut m.dma(&mut t));
        }
        (m, ch, mem)
    }

    #[test]
    fn a_channel_program_runs_a_command_through_the_registers() {
        let (m, ch, _) = channel_command(3);
        assert!(!ch.running() && !m.irq());
        assert_eq!(m.scsi_commands[3], 1);
        assert_eq!(m.conn.as_ref().map(|c| c.phase), Some(Phase::DataIn));
    }

    #[test]
    fn a_channel_program_leaves_for_its_error_exit_when_nobody_answers() {
        let (m, ch, _) = channel_command(5);
        assert!(!ch.running());
        assert_eq!((m.timeouts[5], m.commands), (1, 1));
        assert!(m.irq(), "the exit opened the mask");
    }

    fn empty() -> Ncr5380 {
        Ncr5380::default()
    }

    fn disk() -> (Ncr5380, Vec<u8>) {
        let image: Vec<u8> = (0..64 * 512).map(|i| (i / 512 * 3 + i % 7) as u8).collect();
        let mut t = Ncr5380::default();
        t.attach_disk(3, image.clone());
        (t, image)
    }

    /// Wait for the next interrupt and return (interrupt, exception),
    /// acknowledged.
    fn wait(m: &mut Mesh, t: &mut Ncr5380) -> (u8, u8) {
        for _ in 0..1000 {
            if m.read(10, t) != 0 {
                break;
            }
            m.advance(100, t);
        }
        let r = (m.read(10, t), m.read(7, t));
        m.write(10, 0xFF, t);
        r
    }

    #[test]
    fn arbitration_is_won_and_a_selection_times_out() {
        let mut t = empty();
        let mut m = Mesh::new();
        m.write(3, seq::RESET_MESH, &mut t);
        assert_eq!(m.read(10, &mut t), INT_CMD_DONE);
        assert!(!m.irq(), "masked until the driver enables it");
        m.write(10, 0xFF, &mut t);
        m.write(9, 7, &mut t);
        assert_eq!(m.read(14, &mut t), MESH_ID);
        m.write(11, 7, &mut t);
        m.write(12, 3, &mut t);
        m.write(3, seq::ARBITRATE, &mut t);
        assert!(m.irq());
        assert_eq!(m.read(10, &mut t), INT_CMD_DONE);
        assert_eq!(m.read(7, &mut t), 0);
        m.write(10, INT_CMD_DONE, &mut t);
        assert!(!m.irq());
        m.write(3, seq::SELECT | seq::ATN, &mut t);
        assert_eq!(m.read(5, &mut t) & BS1_SEL, BS1_SEL);
        m.advance(100, &mut t);
        assert!(!m.irq(), "the time-out takes a while");
        m.advance(SELECT_CYCLES as u32, &mut t);
        assert!(m.irq());
        assert_eq!(m.read(10, &mut t), INT_EXCEPTION);
        assert_eq!(m.read(7, &mut t), EXC_SEL_TIMEOUT);
        assert_eq!(m.timeouts[3], 1);
        assert!(!m.connected());
        // Acknowledging the exception clears its register and the line.
        m.write(10, INT_EXCEPTION, &mut t);
        assert_eq!(m.read(7, &mut t), 0);
        assert!(!m.irq());
        m.write(3, seq::BUS_FREE, &mut t);
        assert_eq!(m.read(10, &mut t), INT_CMD_DONE);
    }

    #[test]
    fn the_count_and_id_registers_read_back() {
        let mut t = empty();
        let mut m = Mesh::new();
        m.write(0, 0x34, &mut t);
        m.write(1, 0x12, &mut t);
        assert_eq!((m.read(1, &mut t), m.read(0, &mut t)), (0x12, 0x34));
        m.write(15, 25, &mut t);
        assert_eq!(m.read(15, &mut t), 25);
        m.write(2, 0xAA, &mut t);
        assert_eq!(m.read(6, &mut t), 1);
        m.write(3, seq::FLUSH_FIFO, &mut t);
        assert_eq!(m.read(6, &mut t), 0);
        assert_eq!(m.read(10, &mut t), 0, "a flush raises nothing");
        // A phase command with nothing connected is a phase mismatch.
        m.write(3, seq::DATA_IN, &mut t);
        assert_eq!(m.read(7, &mut t), EXC_PHASE_MISMATCH);
    }

    /// The phase lines after a phase. After an output phase (or a
    /// mismatch) REQ is back by the second read; after a completed input
    /// phase it stays low until the next sequence command (ACK held).
    fn phase(m: &mut Mesh, t: &mut Ncr5380) -> u8 {
        let first = m.read(4, t);
        let second = m.read(4, t);
        assert_eq!(first & 7, second & 7);
        let after_input = m.xfer.is_none() && m.ack_held;
        let req = if after_input { 0 } else { BS0_REQ };
        assert_eq!(second & BS0_REQ, req, "REQ after the gap");
        second & 7
    }

    /// Select the disk with ATN and run `cdb` through the phases with the
    /// FIFO; returns the data read (for a read) and the status byte.
    fn run(m: &mut Mesh, t: &mut Ncr5380, cdb: &[u8], out: &[u8], n_in: usize) -> (Vec<u8>, u8) {
        m.write(12, 3, t);
        m.write(3, seq::ARBITRATE, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        m.write(3, seq::SELECT | seq::ATN, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        assert_eq!(m.read(5, t) & BS1_BSY, BS1_BSY);
        assert_eq!(m.read(4, t), BS0_REQ | Phase::MsgOut as u8);
        // IDENTIFY.
        m.write(0, 1, t);
        m.write(1, 0, t);
        m.write(3, seq::MSG_OUT, t);
        m.write(2, 0xC0, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        assert_eq!(phase(m, t), Phase::Command as u8);
        // The command bytes: FIFO first, then the sequence command.
        for b in cdb {
            m.write(2, *b, t);
        }
        m.write(0, cdb.len() as u8, t);
        m.write(3, seq::COMMAND, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        let mut data = Vec::new();
        if n_in > 0 {
            assert_eq!(phase(m, t), Phase::DataIn as u8);
            m.write(0, n_in as u8, t);
            m.write(1, (n_in >> 8) as u8, t);
            m.write(3, seq::DATA_IN, t);
            while data.len() < n_in {
                assert!(m.read(6, t) > 0, "bytes in the FIFO");
                data.push(m.read(2, t));
            }
            assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        }
        if !out.is_empty() {
            assert_eq!(phase(m, t), Phase::DataOut as u8);
            m.write(0, out.len() as u8, t);
            m.write(1, (out.len() >> 8) as u8, t);
            m.write(3, seq::DATA_OUT, t);
            for b in out {
                m.write(2, *b, t);
            }
            assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        }
        assert_eq!(phase(m, t), Phase::Status as u8);
        m.write(0, 1, t);
        m.write(1, 0, t);
        m.write(3, seq::STATUS, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        let status = m.read(2, t);
        assert_eq!(phase(m, t), Phase::MsgIn as u8);
        m.write(0, 1, t);
        m.write(3, seq::MSG_IN, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        assert_eq!(m.read(2, t), 0, "COMMAND COMPLETE");
        m.write(3, seq::BUS_FREE, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        assert!(!m.connected());
        assert_eq!(m.read(5, t), 0);
        (data, status)
    }

    #[test]
    fn a_disk_is_read_and_written_through_the_fifo() {
        let (mut t, image) = disk();
        let mut m = Mesh::new();
        m.write(3, seq::RESET_MESH, &mut t);
        m.write(10, 0xFF, &mut t);
        // INQUIRY: a direct-access device.
        let (inq, st) = run(&mut m, &mut t, &[0x12, 0, 0, 0, 36, 0], &[], 36);
        assert_eq!((st, inq[0]), (0, 0));
        // READ (6): one block from block 5.
        let (data, st) = run(&mut m, &mut t, &[0x08, 0, 0, 5, 1, 0], &[], 512);
        assert_eq!(st, 0);
        assert_eq!(data, image[5 * 512..6 * 512]);
        // WRITE (10): one block to block 9, then read it back.
        let block: Vec<u8> = (0..512).map(|i| (i * 5) as u8).collect();
        let (_, st) = run(
            &mut m,
            &mut t,
            &[0x2A, 0, 0, 0, 0, 9, 0, 0, 1, 0],
            &block,
            0,
        );
        assert_eq!(st, 0);
        assert_eq!(t.disk_at(3).unwrap()[9 * 512..10 * 512], block[..]);
        let (data, _) = run(&mut m, &mut t, &[0x28, 0, 0, 0, 0, 9, 0, 0, 1, 0], &[], 512);
        assert_eq!(data, block);
        // TEST UNIT READY goes straight to the status phase.
        let (_, st) = run(&mut m, &mut t, &[0, 0, 0, 0, 0, 0], &[], 0);
        assert_eq!(st, 0);
        assert_eq!(m.scsi_commands[3], 5);
    }

    /// The Beige G3's ROM driver after STATUS: its interrupt routine reads
    /// bus status 0 once for the phase, it reads the status byte, then it
    /// polls until REQ is low before it starts MESSAGE IN. REQ used to come
    /// back on the second read, so the driver stopped there for ever after
    /// its first command.
    #[test]
    fn req_stays_low_after_an_input_phase_until_the_next_command() {
        let (mut t, _) = disk();
        let mut m = Mesh::new();
        m.write(12, 3, &mut t);
        m.write(3, seq::ARBITRATE, &mut t);
        wait(&mut m, &mut t);
        m.write(3, seq::SELECT, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        // TEST UNIT READY: COMMAND (output), then STATUS.
        for b in [0, 0, 0, 0, 0, 0] {
            m.write(2, b, &mut t);
        }
        m.write(0, 6, &mut t);
        m.write(1, 0, &mut t);
        m.write(3, seq::COMMAND, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        // After an output phase the gap is one read.
        assert_eq!(m.read(4, &mut t), Phase::Status as u8);
        assert_eq!(m.read(4, &mut t), BS0_REQ | Phase::Status as u8);
        m.write(0, 1, &mut t);
        m.write(3, seq::STATUS, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        // The interrupt routine's read, the status byte, then the poll.
        assert_eq!(m.read(4, &mut t), Phase::MsgIn as u8);
        assert_eq!(m.read(6, &mut t), 1);
        assert_eq!(m.read(2, &mut t), 0, "GOOD");
        for _ in 0..100 {
            assert_eq!(m.read(4, &mut t) & BS0_REQ, 0, "ACK held: REQ low");
        }
        // MESSAGE IN lets go of ACK and takes COMMAND COMPLETE.
        m.write(0, 1, &mut t);
        m.write(3, seq::MSG_IN, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        assert_eq!(m.read(2, &mut t), 0, "COMMAND COMPLETE");
        m.write(3, seq::BUS_FREE, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        assert!(!m.connected());
    }

    #[test]
    fn a_data_phase_that_ends_early_is_a_phase_mismatch_with_a_residual_count() {
        let (mut t, _) = disk();
        let mut m = Mesh::new();
        m.write(12, 3, &mut t);
        m.write(3, seq::ARBITRATE, &mut t);
        wait(&mut m, &mut t);
        // Selected without ATN: the command phase comes at once.
        m.write(3, seq::SELECT, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        assert_eq!(phase(&mut m, &mut t), Phase::Command as u8);
        for b in [0x12, 0, 0, 0, 5, 0] {
            m.write(2, b, &mut t);
        }
        m.write(0, 6, &mut t);
        m.write(3, seq::COMMAND, &mut t);
        wait(&mut m, &mut t);
        // Ask for 16 bytes of the 5 the target sends.
        m.write(0, 16, &mut t);
        m.write(3, seq::DATA_IN, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_EXCEPTION, EXC_PHASE_MISMATCH));
        assert_eq!(m.read(6, &mut t), 5, "the bytes that came are in the FIFO");
        assert_eq!(m.read(0, &mut t), 11, "the residual count");
        assert_eq!(phase(&mut m, &mut t), Phase::Status as u8);
        // "Expect bus free" with the target still there is a mismatch that
        // leaves the connection alone.
        m.write(3, seq::BUS_FREE, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_EXCEPTION, EXC_PHASE_MISMATCH));
        assert!(m.connected());
        assert_eq!(phase(&mut m, &mut t), Phase::Status as u8);
        // The wrong phase command is a mismatch too.
        m.write(3, seq::FLUSH_FIFO, &mut t);
        m.write(0, 1, &mut t);
        m.write(3, seq::MSG_IN, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_EXCEPTION, EXC_PHASE_MISMATCH));
    }

    #[test]
    fn data_phases_can_use_the_dbdma_channel() {
        let (mut t, image) = disk();
        let mut m = Mesh::new();
        m.write(12, 3, &mut t);
        m.write(3, seq::ARBITRATE, &mut t);
        wait(&mut m, &mut t);
        m.write(3, seq::SELECT, &mut t);
        wait(&mut m, &mut t);
        for b in [0x08, 0, 0, 2, 2, 0] {
            m.write(2, b, &mut t);
        }
        m.write(0, 6, &mut t);
        m.write(3, seq::COMMAND, &mut t);
        wait(&mut m, &mut t);
        m.write(0, 0, &mut t);
        m.write(1, 4, &mut t); // 1024
        m.write(3, seq::DATA_IN | seq::DMA, &mut t);
        assert_eq!(m.read(6, &mut t), 0, "nothing goes through the FIFO");
        let mut buf = vec![0u8; 600];
        assert_eq!(m.dma(&mut t).dma_read(&mut buf), 600);
        assert!(!m.dma(&mut t).dma_done());
        let mut rest = vec![0u8; 600];
        assert_eq!(m.dma(&mut t).dma_read(&mut rest), 424);
        assert!(m.dma(&mut t).dma_done());
        buf.extend_from_slice(&rest[..424]);
        assert_eq!(buf, image[2 * 512..4 * 512]);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        assert_eq!(phase(&mut m, &mut t), Phase::Status as u8);
    }

    /// Select the disk without ATN and send `cdb` through the FIFO.
    fn command(m: &mut Mesh, t: &mut Ncr5380, cdb: &[u8]) {
        m.write(12, 3, t);
        m.write(3, seq::ARBITRATE, t);
        wait(m, t);
        m.write(3, seq::SELECT, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
        for b in cdb {
            m.write(2, *b, t);
        }
        m.write(0, cdb.len() as u8, t);
        m.write(1, 0, t);
        m.write(3, seq::COMMAND, t);
        assert_eq!(wait(m, t), (INT_CMD_DONE, 0));
    }

    /// The DBDMA channel's other paths: it moves nothing without a DMA
    /// phase or against the phase's direction, a DATA OUT phase takes the
    /// count's worth of what the channel offers, and an input phase the
    /// target ends early is a phase mismatch with a residual count.
    #[test]
    fn the_dbdma_channel_writes_a_disk_and_sees_a_phase_end_early() {
        let (mut t, _) = disk();
        let mut m = Mesh::new();
        assert_eq!(m.dma(&mut t).dma_read(&mut [0; 8]), 0);
        assert_eq!(m.dma(&mut t).dma_write(&[0; 8]), 0);
        // WRITE (10): one block to block 7.
        let block: Vec<u8> = (0..512).map(|i| (i * 11) as u8).collect();
        command(&mut m, &mut t, &[0x2A, 0, 0, 0, 0, 7, 0, 0, 1, 0]);
        assert_eq!(phase(&mut m, &mut t), Phase::DataOut as u8);
        // A FIFO phase is not the channel's.
        m.write(0, 0, &mut t);
        m.write(1, 2, &mut t);
        m.write(3, seq::DATA_OUT | seq::DMA, &mut t);
        m.dma(&mut t).dma_start();
        assert!(!m.dma(&mut t).dma_done());
        assert_eq!(m.dma(&mut t).dma_read(&mut [0; 8]), 0, "an output phase");
        assert_eq!(m.dma(&mut t).dma_write(&block[..200]), 200);
        assert_eq!(
            (m.read(1, &mut t), m.read(0, &mut t)),
            (1, 0x38),
            "312 left"
        );
        assert!(!m.dma(&mut t).dma_done());
        assert_eq!(m.read(10, &mut t), 0, "not done yet");
        // More than the count is offered: the count's worth is taken.
        let mut rest = block[200..].to_vec();
        rest.extend([0xEE; 40]);
        assert_eq!(m.dma(&mut t).dma_write(&rest), 312);
        assert!(m.dma(&mut t).dma_done());
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        assert_eq!(t.disk_at(3).unwrap()[7 * 512..8 * 512], block[..]);
        assert_eq!(phase(&mut m, &mut t), Phase::Status as u8);
        assert_eq!(m.dma(&mut t).dma_write(&[0; 8]), 0, "the phase is over");
        m.write(0, 1, &mut t);
        m.write(3, seq::STATUS, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        assert_eq!(m.read(2, &mut t), 0, "GOOD");
        m.write(0, 1, &mut t);
        m.write(3, seq::MSG_IN, &mut t);
        wait(&mut m, &mut t);
        m.read(2, &mut t);
        m.write(3, seq::BUS_FREE, &mut t);
        assert_eq!(wait(&mut m, &mut t), (INT_CMD_DONE, 0));
        // INQUIRY gives 5 bytes of the 16 the channel is to take.
        command(&mut m, &mut t, &[0x12, 0, 0, 0, 5, 0]);
        m.write(0, 16, &mut t);
        m.write(3, seq::DATA_IN | seq::DMA, &mut t);
        let mut buf = [0xFFu8; 16];
        assert_eq!(m.dma(&mut t).dma_write(&buf), 0, "an input phase");
        assert_eq!(m.dma(&mut t).dma_read(&mut buf), 5);
        assert_eq!(buf[0], 0, "a direct-access device");
        assert_eq!(wait(&mut m, &mut t), (INT_EXCEPTION, EXC_PHASE_MISMATCH));
        assert_eq!(m.read(0, &mut t), 11, "the residual count");
        assert_eq!(m.read(6, &mut t), 0, "nothing in the FIFO");
        assert_eq!(phase(&mut m, &mut t), Phase::Status as u8);
    }
}
