//! NCR 53C96 (ESP-class) SCSI controller as the Quadra 700 uses it:
//! initiator mode, FIFO and pseudo-DMA data transfers, no synchronous
//! transfers, no reselection. The targets are the disks and CD-ROM drives of
//! [`Ncr5380`], which run each command in one step
//! ([`Ncr5380::host_begin`]); this chip sequences the bus phases the driver
//! sees (selection, data, status, message, bus free) and their interrupts.
//!
//! Registers (read / write), index = address bit 4-7:
//! 0 transfer count low, 1 transfer count mid, 2 FIFO, 3 command,
//! 4 status / destination bus ID, 5 interrupt / select timeout,
//! 6 sequence step / sync period, 7 FIFO flags / sync offset,
//! 8 configuration 1, 9 clock conversion, A test, B configuration 2,
//! C configuration 3, E transfer count high (53C96).
//!
//! Commands (bit 7 = DMA): 00 NOP, 01 flush FIFO, 02 reset chip, 03 reset
//! SCSI bus, 10 transfer information, 11 initiator command complete
//! (status and message byte into the FIFO), 12 message accepted (bus free),
//! 18 transfer pad, 1A/1B set/reset ATN, 41 select without ATN, 42 select
//! with ATN (message byte then CDB), 43 select with ATN and stop, 44/45
//! enable/disable selection, 46 select with ATN3.

use crate::scsi::{HostXfer, Ncr5380};
use std::collections::VecDeque;

// Status register bits.
const ST_INT: u8 = 0x80;
const ST_TC: u8 = 0x10;
// Interrupt register bits.
const INT_FUNC_DONE: u8 = 0x08;
const INT_BUS_SERVICE: u8 = 0x10;
const INT_DISCONNECT: u8 = 0x20;
const INT_ILLEGAL: u8 = 0x40;
const INT_RESET: u8 = 0x80;

/// SCSI bus phase bits as the status register shows them (MSG, C/D, I/O).
const PH_DATA_OUT: u8 = 0b000;
const PH_DATA_IN: u8 = 0b001;
const PH_COMMAND: u8 = 0b010;
const PH_STATUS: u8 = 0b011;
const PH_MSG_IN: u8 = 0b111;

/// Command length by operation-code group.
fn cdb_len(op: u8) -> usize {
    match op >> 5 {
        1 | 2 => 10,
        5 => 12,
        _ => 6,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Phase {
    Free,
    DataIn {
        buf: Vec<u8>,
        pos: usize,
    },
    DataOut {
        want: usize,
        buf: Vec<u8>,
    },
    /// Selected and collecting the command bytes (`skip` message bytes first).
    Command {
        skip: usize,
        buf: Vec<u8>,
    },
    Status,
    MsgIn,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Ncr53c96 {
    tc: u32,
    /// The value last written to the count registers: every DMA command
    /// starts counting from it again.
    tc_start: u32,
    /// The transfer count was loaded and has run down to zero.
    tc_zero: bool,
    fifo: VecDeque<u8>,
    cmd: u8,
    dest_id: u8,
    intr: u8,
    step: u8,
    cfg1: u8,
    cfg2: u8,
    cfg3: u8,
    clock: u8,
    sync_period: u8,
    sync_offset: u8,
    sel_timeout: u8,
    phase: Phase,
    /// A DMA command is waiting for its bytes through the DMA port.
    dma_pending: bool,
    /// Status byte of the finished command.
    status_byte: u8,
    /// The message-in byte has been transferred and waits for MESSAGE ACCEPTED.
    #[serde(default)]
    msg_taken: bool,
    /// Commands written so far (diagnostics).
    pub commands: u32,
}

impl Default for Ncr53c96 {
    fn default() -> Self {
        Ncr53c96 {
            tc: 0,
            tc_start: 0,
            tc_zero: false,
            fifo: VecDeque::new(),
            cmd: 0,
            dest_id: 0,
            intr: 0,
            step: 0,
            cfg1: 0,
            cfg2: 0,
            cfg3: 0,
            clock: 0,
            sync_period: 0,
            sync_offset: 0,
            sel_timeout: 0,
            phase: Phase::Free,
            dma_pending: false,
            status_byte: 0,
            msg_taken: false,
            commands: 0,
        }
    }
}

impl Ncr53c96 {
    pub fn new() -> Ncr53c96 {
        Ncr53c96::default()
    }

    /// The interrupt output.
    pub fn irq(&self) -> bool {
        self.intr != 0
    }

    /// A one-line description of the bus state (diagnostics).
    pub fn describe(&self) -> String {
        format!(
            "phase {:?} tc {} start {} fifo {:02X?} intr {:02X} step {} dest {} cfg {:02X}/{:02X}/{:02X}",
            self.phase, self.tc, self.tc_start, self.fifo, self.intr, self.step, self.dest_id,
            self.cfg1, self.cfg2, self.cfg3
        )
    }

    /// The data request line: a DMA command is running and the transfer count
    /// has not run out.
    pub fn drq(&self) -> bool {
        self.dma_pending
            && match self.phase {
                Phase::Command { .. } | Phase::DataOut { .. } => self.tc > 0,
                Phase::DataIn { .. } => self.tc > 0 || !self.fifo.is_empty(),
                _ => !self.fifo.is_empty(),
            }
    }

    fn bus_phase_bits(&self) -> u8 {
        match &self.phase {
            Phase::DataIn { .. } => PH_DATA_IN,
            Phase::DataOut { .. } => PH_DATA_OUT,
            Phase::Command { .. } => PH_COMMAND,
            Phase::Status => PH_STATUS,
            Phase::MsgIn => PH_MSG_IN,
            Phase::Free => 0,
        }
    }

    fn status(&self) -> u8 {
        let mut s = self.bus_phase_bits();
        // The terminal-count bit is set while the transfer counter is zero
        // (also after a reset: the ROM looks for exactly that).
        if self.tc == 0 {
            s |= ST_TC;
        }
        if self.intr != 0 {
            s |= ST_INT;
        }
        s
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 0xF {
            0 => self.tc as u8,
            1 => (self.tc >> 8) as u8,
            2 => self.fifo.pop_front().unwrap_or(0),
            3 => self.cmd,
            4 => self.status(),
            5 => {
                // Reading the interrupt register clears it (and the step).
                let v = self.intr;
                self.intr = 0;
                v
            }
            6 => self.step & 7,
            7 => {
                // The chip fills its FIFO from the bus while a DMA data-in
                // lasts, whoever empties it: the PDM Power Macs' ROM reads
                // it through the pseudo-DMA port 16 bytes at a time and
                // waits for the flags to show the next 16.
                if self.dma_pending && self.fifo.is_empty() {
                    self.preload();
                }
                (self.fifo.len() as u8 & 0x1F) | (self.step & 7) << 5
            }
            8 => self.cfg1,
            9 => self.clock,
            0xA => 0,
            0xB => self.cfg2,
            0xC => self.cfg3,
            0xE => (self.tc >> 16) as u8,
            0xF => 0,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u8, v: u8, scsi: &mut Ncr5380) {
        match reg & 0xF {
            0 => {
                self.tc = (self.tc & !0xFF) | u32::from(v);
                self.tc_start = self.tc;
                self.tc_zero = false;
            }
            1 => {
                self.tc = (self.tc & !0xFF00) | u32::from(v) << 8;
                self.tc_start = self.tc;
                self.tc_zero = false;
            }
            2 => {
                if matches!(self.phase, Phase::Command { .. }) && self.dma_pending {
                    // Selected with a DMA command and asking for the
                    // command: the chip passes what is put in the FIFO on
                    // to the target. (Without DMA the bytes wait in the
                    // FIFO for Transfer Information.)
                    self.command_byte(v, scsi);
                } else if self.fifo.len() < 16 {
                    self.fifo.push_back(v);
                }
            }
            3 => self.command(v, scsi),
            4 => self.dest_id = v & 7,
            5 => self.sel_timeout = v,
            6 => self.sync_period = v,
            7 => self.sync_offset = v,
            8 => self.cfg1 = v,
            9 => self.clock = v,
            0xB => self.cfg2 = v,
            0xC => self.cfg3 = v,
            0xE => {
                self.tc = (self.tc & 0xFFFF) | u32::from(v) << 16;
                self.tc_start = self.tc;
            }
            _ => {}
        }
    }

    /// The DMA port was read: the next byte out of the FIFO, which the
    /// target's data fills 16 bytes at a time while the transfer count lasts
    /// (all ones when there is nothing).
    pub fn dma_read(&mut self) -> u8 {
        if self.fifo.is_empty() {
            self.preload();
        }
        let v = self.fifo.pop_front().unwrap_or(0xFF);
        // The target had fewer bytes than the transfer count: the transfer
        // is over when the last one has been read (`preload` raised its
        // interrupt at the phase change).
        if self.dma_pending
            && self.fifo.is_empty()
            && self.tc > 0
            && matches!(self.phase, Phase::Status)
        {
            self.dma_pending = false;
        }
        v
    }

    /// Move data-in bytes from the target into the FIFO (as many as the
    /// transfer count and the FIFO's 16 bytes allow). The count running out
    /// is the terminal count and a bus-service interrupt.
    fn preload(&mut self) {
        let Phase::DataIn { buf, pos } = &mut self.phase else {
            return;
        };
        let room = 16usize.saturating_sub(self.fifo.len());
        let n = room.min(self.tc as usize).min(buf.len() - *pos);
        for _ in 0..n {
            self.fifo.push_back(buf[*pos]);
            *pos += 1;
        }
        self.tc -= n as u32;
        if n > 0 && self.tc == 0 {
            self.tc_zero = true;
            self.intr |= INT_BUS_SERVICE;
        }
        if *pos >= buf.len() {
            self.phase = Phase::Status;
            // The phase change ends a transfer whose count is not used
            // up, with a bus service interrupt, the count still short of
            // zero (a driver waiting for the terminal count would wait for
            // ever). The last bytes are still in the FIFO for the host,
            // and DRQ stays up for them: the Quadra's ROM waits for the
            // interrupt before it reads them.
            if self.tc > 0 && self.dma_pending {
                self.intr |= INT_BUS_SERVICE;
            }
        }
    }

    /// The DMA port was written: a command byte after a selection, or a
    /// data-out byte.
    pub fn dma_write(&mut self, v: u8, scsi: &mut Ncr5380) {
        if matches!(self.phase, Phase::Command { .. }) {
            self.tc = self.tc.saturating_sub(1);
            // Bytes the driver left in the FIFO come before the DMA ones.
            let queued: Vec<u8> = self.fifo.drain(..).collect();
            for b in queued {
                self.command_byte(b, scsi);
            }
            self.command_byte(v, scsi);
            // The DMA count ran out with the command complete: the chip reports
            // it (a command finished through the FIFO raises nothing for a write).
            if !matches!(self.phase, Phase::Command { .. }) {
                self.intr |= INT_FUNC_DONE | INT_BUS_SERVICE;
            }
            return;
        }
        if let Phase::DataOut { want, buf } = &mut self.phase {
            buf.push(v);
            self.tc = self.tc.saturating_sub(1);
            if buf.len() >= *want {
                let data = std::mem::take(buf);
                scsi.host_supply(&data);
                self.status_byte = scsi.host_status();
                self.phase = Phase::Status;
                self.tc_zero = true;
                self.intr |= INT_BUS_SERVICE;
            } else if self.tc == 0 {
                self.tc_zero = true;
                self.intr |= INT_BUS_SERVICE;
            }
        }
    }

    fn command(&mut self, v: u8, scsi: &mut Ncr5380) {
        self.cmd = v;
        self.commands += 1;
        // Flushing the FIFO does not cancel a running sequence.
        if v & 0x7F != 0x01 {
            self.dma_pending = false;
        }
        let dma = v & 0x80 != 0;
        if dma {
            // A DMA command counts from the programmed value (zero means 64K).
            self.tc = if self.tc_start == 0 {
                0x1_0000
            } else {
                self.tc_start
            };
        }
        match v & 0x7F {
            0x00 => {}
            0x01 => self.fifo.clear(),
            0x02 => {
                // Reset chip: registers and bus state back to power-on.
                let commands = self.commands;
                *self = Ncr53c96::default();
                self.commands = commands;
            }
            0x03 => {
                // Reset SCSI bus: a reset interrupt unless it is disabled.
                self.phase = Phase::Free;
                if self.cfg1 & 0x40 == 0 {
                    self.intr |= INT_RESET;
                }
            }
            0x10 => self.transfer_info(dma, scsi),
            0x11 => {
                // Data bytes nobody read are not the status: the Quadra's
                // ROM takes the rest of a block it wanted 512 bytes of with
                // one Transfer Information a byte and never reads the FIFO
                // (see `a_read_cut_short_is_drained_and_its_status_read`).
                self.fifo.clear();
                self.fifo.push_back(self.status_byte);
                self.fifo.push_back(0); // COMMAND COMPLETE
                self.phase = Phase::MsgIn;
                self.msg_taken = true;
                self.intr |= INT_FUNC_DONE;
                self.step = 4;
            }
            0x12 => {
                self.phase = Phase::Free;
                self.intr |= INT_DISCONNECT;
            }
            0x18 => {
                // Transfer pad: the count's worth of the target's data-in
                // bytes are taken off the bus and dropped (the ROM ends a
                // read of fewer bytes than the target sends this way: 512
                // bytes of a CD-ROM drive's 2048-byte block), or as many
                // zero bytes go out.
                let n = self.tc as usize;
                match &mut self.phase {
                    Phase::DataIn { buf, pos } => {
                        *pos = (*pos + n).min(buf.len());
                        if *pos >= buf.len() {
                            self.phase = Phase::Status;
                        }
                    }
                    Phase::DataOut { want, buf } => {
                        let n = n.min(want.saturating_sub(buf.len()));
                        buf.resize(buf.len() + n, 0);
                        if buf.len() >= *want {
                            let data = std::mem::take(buf);
                            scsi.host_supply(&data);
                            self.status_byte = scsi.host_status();
                            self.phase = Phase::Status;
                        }
                    }
                    _ => {}
                }
                self.tc = 0;
                self.tc_zero = true;
                self.intr |= INT_BUS_SERVICE;
            }
            0x1A | 0x1B | 0x44 | 0x45 => {}
            0x41 | 0x42 | 0x43 | 0x46 => {
                if !scsi.has_target(self.dest_id) {
                    // Nobody answers the selection: it times out.
                    self.phase = Phase::Free;
                    self.fifo.clear();
                    self.intr |= INT_DISCONNECT;
                    self.step = 0;
                } else {
                    let skip = match v & 0x7F {
                        0x41 => 0,
                        0x46 => 3,
                        _ => 1,
                    };
                    self.phase = Phase::Command {
                        skip,
                        buf: Vec::new(),
                    };
                    self.step = 2;
                    self.dma_pending = dma;
                    // Bytes already in the FIFO belong to the command.
                    let queued: Vec<u8> = self.fifo.drain(..).collect();
                    for b in queued {
                        self.command_byte(b, scsi);
                    }
                    if matches!(self.phase, Phase::Command { .. }) && !dma {
                        // Selected; the target now asks for the rest. (A
                        // DMA select is not over until the command bytes
                        // have gone through the DMA port: it asks for
                        // them with DRQ and interrupts when they are out.
                        // Mac OS 8's SCSI Manager takes an interrupt
                        // before that for a failed selection.)
                        self.intr |= INT_FUNC_DONE | INT_BUS_SERVICE;
                    }
                }
            }
            _ => {}
        }
    }

    /// One byte of the selection message or the command. When the command is
    /// complete the target runs it and the bus moves on to the data or
    /// status phase.
    fn command_byte(&mut self, v: u8, scsi: &mut Ncr5380) {
        let Phase::Command { skip, buf } = &mut self.phase else {
            return;
        };
        if *skip > 0 {
            *skip -= 1;
            return;
        }
        buf.push(v);
        if buf.len() < cdb_len(buf[0]) {
            return;
        }
        let cdb = std::mem::take(buf);
        self.step = 4;
        match scsi.host_begin(self.dest_id, &cdb) {
            Some(HostXfer::In(buf)) => {
                // The status that follows the data is this command's (not
                // the one a previous command left, e.g. a CHECK CONDITION
                // from another target).
                self.status_byte = scsi.host_status();
                self.phase = Phase::DataIn { buf, pos: 0 };
            }
            Some(HostXfer::Out(want)) => {
                self.phase = Phase::DataOut {
                    want,
                    buf: Vec::new(),
                }
            }
            Some(HostXfer::None) | None => {
                self.status_byte = scsi.host_status();
                self.phase = Phase::Status;
            }
        }
        // A write goes on at once into its data phase, which the driver starts
        // with a DMA transfer: an interrupt still pending would end that
        // transfer before the first byte.
        if !(self.dma_pending && matches!(self.phase, Phase::DataOut { .. })) {
            self.intr |= INT_FUNC_DONE | INT_BUS_SERVICE;
        }
    }

    fn transfer_info(&mut self, dma: bool, scsi: &mut Ncr5380) {
        if matches!(self.phase, Phase::Command { .. }) {
            // The command bytes the driver put in the FIFO go first; with DMA
            // the rest follows through the DMA port.
            let queued: Vec<u8> = self.fifo.drain(..).collect();
            for b in queued {
                self.command_byte(b, scsi);
            }
            if matches!(self.phase, Phase::Command { .. }) {
                if dma {
                    self.dma_pending = true;
                    self.tc_zero = false;
                } else {
                    self.intr |= INT_BUS_SERVICE;
                }
            }
            return;
        }
        match &mut self.phase {
            Phase::DataIn { buf, pos } if !dma => {
                // One byte through the FIFO.
                if let Some(b) = buf.get(*pos).copied() {
                    // A full FIFO loses its newest byte to the next one.
                    if self.fifo.len() >= 16 {
                        self.fifo.pop_back();
                    }
                    self.fifo.push_back(b);
                    *pos += 1;
                }
                if *pos >= buf.len() {
                    self.phase = Phase::Status;
                }
                self.intr |= INT_BUS_SERVICE;
            }
            Phase::DataIn { .. } => {
                // The target's bytes go into the FIFO, then out of the DMA port.
                self.tc_zero = false;
                self.dma_pending = true;
                self.preload();
            }
            // Programmed I/O: the bytes the driver put in the FIFO go to the target
            // (16 at most per command); each command ends with a bus service
            // interrupt, the last one with the data phase over.
            Phase::DataOut { want, buf } if !dma => {
                while let Some(b) = self.fifo.pop_front() {
                    if buf.len() < *want {
                        buf.push(b);
                    }
                }
                self.intr |= INT_BUS_SERVICE;
                if buf.len() >= *want {
                    let data = std::mem::take(buf);
                    scsi.host_supply(&data);
                    self.status_byte = scsi.host_status();
                    self.phase = Phase::Status;
                }
            }
            Phase::DataOut { want, buf } => {
                // Bytes the driver put in the FIFO go out before the DMA
                // ones, and the count is only the DMA ones: the LC 580's ROM
                // writes the first bytes of a buffer that is not long
                // aligned through the FIFO, then waits for the FIFO to
                // empty (see `fifo_bytes_go_out_before_a_dma_write`).
                while let Some(b) = self.fifo.pop_front() {
                    if buf.len() < *want {
                        buf.push(b);
                    }
                }
                if buf.len() >= *want {
                    let data = std::mem::take(buf);
                    scsi.host_supply(&data);
                    self.status_byte = scsi.host_status();
                    self.phase = Phase::Status;
                    self.tc_zero = true;
                    self.intr |= INT_BUS_SERVICE;
                } else {
                    self.tc_zero = false;
                    self.dma_pending = true;
                }
            }
            Phase::Status => {
                self.fifo.push_back(self.status_byte);
                self.phase = Phase::MsgIn;
                self.msg_taken = false;
                self.intr |= INT_BUS_SERVICE;
            }
            Phase::MsgIn => {
                // The message byte comes through with ACK held: function
                // complete, and the bus stays in MESSAGE IN until the driver
                // sends MESSAGE ACCEPTED.
                if !self.msg_taken {
                    self.fifo.push_back(0);
                    self.msg_taken = true;
                }
                self.intr |= INT_FUNC_DONE;
            }
            Phase::Command { .. } => {}
            // Nothing is connected: the chip rejects the command.
            Phase::Free => self.intr |= INT_ILLEGAL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk() -> Ncr5380 {
        let mut s = Ncr5380::default();
        let mut img = vec![0u8; 64 * 512];
        for (i, b) in img.iter_mut().enumerate() {
            *b = (i / 512) as u8;
        }
        s.attach_disk(0, img);
        s
    }

    fn select_atn(e: &mut Ncr53c96, s: &mut Ncr5380, id: u8, cdb: &[u8]) {
        e.write(4, id, s);
        e.write(2, 0xC0, s); // IDENTIFY
        for &b in cdb {
            e.write(2, b, s);
        }
        e.write(3, 0x42, s); // select with ATN, no DMA
    }

    /// The PDM's pseudo-DMA: the host reads 16 bytes whenever the FIFO
    /// flags show them, and the chip fills the FIFO again from the bus.
    #[test]
    fn the_fifo_flags_show_the_next_bytes_of_a_dma_data_in() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 0, &[0x08, 0, 0, 7, 1, 0]);
        assert_eq!(e.read(5), 0x18);
        e.write(0, 0x00, &mut s);
        e.write(1, 0x02, &mut s);
        e.write(3, 0x90, &mut s);
        let mut got = Vec::new();
        while got.len() < 512 {
            let n = usize::from(e.read(7) & 0x1F);
            assert!(n > 0, "the FIFO stayed empty after {} bytes", got.len());
            got.extend((0..n).map(|_| e.dma_read()));
        }
        assert_eq!(got.len(), 512);
        assert!(got.iter().all(|&b| b == 7));
        assert_eq!(e.read(7) & 0x1F, 0, "nothing past the count");
        assert_eq!(e.read(4) & 7, PH_STATUS);
    }

    #[test]
    fn read_through_the_dma_port_then_status_and_message() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        // READ(6) 2 blocks at LBA 5.
        select_atn(&mut e, &mut s, 0, &[0x08, 0, 0, 5, 2, 0]);
        let st = e.read(4);
        assert_ne!(st & ST_INT, 0);
        assert_eq!(st & 7, PH_DATA_IN);
        assert!(e.irq());
        assert_eq!(e.read(5), 0x18, "function complete + bus service");
        assert!(!e.irq(), "reading INT clears it");
        // Transfer information with DMA: 1024 bytes.
        e.write(0, 0x00, &mut s);
        e.write(1, 0x04, &mut s);
        e.write(3, 0x90, &mut s);
        let data: Vec<u8> = (0..1024).map(|_| e.dma_read()).collect();
        assert!(data[..512].iter().all(|&b| b == 5));
        assert!(data[512..].iter().all(|&b| b == 6));
        assert_eq!(e.read(4) & 7, PH_STATUS);
        assert_ne!(e.read(4) & ST_TC, 0, "terminal count");
        assert_eq!(e.read(5), INT_BUS_SERVICE);
        // Initiator command complete: status and message.
        e.write(3, 0x11, &mut s);
        assert_eq!(e.read(5), INT_FUNC_DONE);
        assert_eq!((e.read(2), e.read(2)), (0, 0));
        e.write(3, 0x12, &mut s);
        assert_eq!(e.read(5), INT_DISCONNECT, "bus free");
    }

    #[test]
    fn write_through_the_dma_port() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 0, &[0x0A, 0, 0, 3, 1, 0]);
        assert_eq!(e.read(4) & 7, PH_DATA_OUT);
        e.read(5);
        e.write(0, 0x00, &mut s);
        e.write(1, 0x02, &mut s);
        e.write(3, 0x90, &mut s);
        for _ in 0..512 {
            e.dma_write(0xEE, &mut s);
        }
        assert_eq!(e.read(4) & 7, PH_STATUS);
        assert!(s.disk().unwrap()[3 * 512..4 * 512]
            .iter()
            .all(|&b| b == 0xEE));
        e.write(3, 0x11, &mut s);
        assert_eq!(e.read(2), 0, "GOOD status");
    }

    #[test]
    fn fifo_bytes_go_out_before_a_dma_write() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 0, &[0x0A, 0, 0, 3, 1, 0]);
        assert_eq!(e.read(4) & 7, PH_DATA_OUT);
        e.read(5);
        e.write(2, 0x11, &mut s);
        e.write(2, 0x22, &mut s);
        e.write(0, 0xFE, &mut s); // 510 through the DMA port
        e.write(1, 0x01, &mut s);
        e.write(3, 0x90, &mut s);
        assert_eq!(e.read(7) & 0x1F, 0, "the FIFO went out first");
        for _ in 0..510 {
            e.dma_write(0xEE, &mut s);
        }
        assert_eq!(e.read(4) & 7, PH_STATUS);
        let blk = &s.disk().unwrap()[3 * 512..4 * 512];
        assert_eq!(&blk[..3], &[0x11, 0x22, 0xEE]);
        assert!(blk[2..].iter().all(|&b| b == 0xEE));
    }

    #[test]
    fn a_dma_select_takes_its_bytes_from_the_port() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        e.write(4, 0, &mut s);
        e.write(0, 11, &mut s); // identify + 10-byte CDB
        e.write(1, 0, &mut s);
        e.write(3, 0xC2, &mut s);
        assert_eq!(
            e.read(4) & 7,
            PH_COMMAND,
            "selected, asking for the command"
        );
        // No interrupt yet: the select is not over until the command is
        // out (Mac OS 8's SCSI Manager takes one here for a selection that
        // failed and gives the read up).
        assert!(e.drq(), "the chip asks for the command bytes");
        assert!(!e.irq());
        for b in [0xC0u8, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0] {
            e.dma_write(b, &mut s);
        }
        assert_eq!(e.read(4) & 7, PH_DATA_IN);
        assert_eq!(e.read(5), 0x18, "function complete + bus service");
        e.write(0, 8, &mut s);
        e.write(1, 0, &mut s);
        e.write(3, 0x90, &mut s);
        assert!(e.drq(), "eight bytes wait in the FIFO");
        let d: Vec<u8> = (0..8).map(|_| e.dma_read()).collect();
        assert_eq!(&d[..4], &63u32.to_be_bytes());
        assert!(!e.drq());
    }

    #[test]
    fn a_write_command_sent_through_the_fifo_leaves_no_interrupt_before_its_data_transfer() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        e.write(4, 0, &mut s);
        e.write(0, 1, &mut s);
        e.write(3, 0xC1, &mut s); // select without ATN, DMA, one byte
        assert!(!e.irq(), "no interrupt before the command is out");
        e.write(3, 0x01, &mut s); // flush FIFO
        for b in [0x0Au8, 0, 0, 3, 1, 0] {
            e.write(2, b, &mut s);
        }
        let st = e.read(4);
        assert_eq!(st & 7, PH_DATA_OUT);
        assert_eq!(st & ST_INT, 0, "nothing pending");
        e.write(0, 0, &mut s);
        e.write(1, 2, &mut s);
        e.write(3, 0x90, &mut s);
        assert!(e.drq(), "the driver may push the data now");
        for _ in 0..512 {
            e.dma_write(0x5A, &mut s);
        }
        assert_eq!(e.read(4) & 7, PH_STATUS);
        assert!(s.disk().unwrap()[3 * 512..4 * 512]
            .iter()
            .all(|&b| b == 0x5A));
    }

    #[test]
    fn a_write_can_go_out_through_the_fifo_sixteen_bytes_per_transfer_information() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 0, &[0x0A, 0, 0, 3, 1, 0]);
        assert_eq!(e.read(4) & 7, PH_DATA_OUT);
        e.read(5);
        for chunk in 0..32 {
            for _ in 0..16 {
                e.write(2, 0x77, &mut s);
            }
            e.write(3, 0x10, &mut s); // transfer information, no DMA
            assert_eq!(e.read(5), INT_BUS_SERVICE, "chunk {chunk}");
        }
        assert_eq!(e.read(4) & 7, PH_STATUS);
        assert!(s.disk().unwrap()[3 * 512..4 * 512]
            .iter()
            .all(|&b| b == 0x77));
    }

    #[test]
    fn a_select_without_the_command_stops_in_the_command_phase_with_a_sequence_step() {
        // The ROM's probe: select with DMA and one byte, then look at the
        // sequence step and the phase.
        let mut s = disk();
        let mut e = Ncr53c96::new();
        e.write(4, 0, &mut s);
        e.write(0, 1, &mut s);
        e.write(3, 0xC1, &mut s);
        assert_ne!(e.read(6) & 7, 0);
        assert_eq!(e.read(4) & 7, PH_COMMAND);
        // Nothing at ID 5: a time-out, sequence step 0, no phase.
        e.read(5);
        e.write(3, 0x03, &mut s);
        e.read(5);
        e.write(4, 5, &mut s);
        e.write(3, 0xC1, &mut s);
        assert_eq!(e.read(6) & 7, 0);
        assert_eq!(e.read(5), INT_DISCONNECT);
    }

    #[test]
    fn selecting_an_absent_target_times_out() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 4, &[0, 0, 0, 0, 0, 0]);
        assert_eq!(e.read(5), INT_DISCONNECT);
        assert_eq!(e.read(4) & 7, 0);
    }

    #[test]
    fn a_reset_chip_clears_registers_and_bus_reset_raises_an_interrupt() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        e.write(8, 0x07, &mut s);
        e.write(3, 0x02, &mut s);
        assert_eq!(e.read(8), 0);
        e.write(3, 0x03, &mut s);
        assert_eq!(e.read(5), INT_RESET);
    }

    /// Status and message through INITIATOR COMMAND COMPLETE, then bus free.
    fn finish(e: &mut Ncr53c96, s: &mut Ncr5380) -> u8 {
        e.write(3, 0x11, s);
        e.read(5);
        let status = e.read(2);
        e.read(2);
        e.write(3, 0x12, s);
        e.read(5);
        status
    }

    #[test]
    fn a_check_condition_is_not_the_status_of_the_next_read() {
        // An empty CD-ROM drive answers CHECK CONDITION; the read from the
        // hard disk that follows ends with its own GOOD status. (The stale
        // byte made the Quadra ROM give up on the hard disk: no boot with an
        // empty drive on the bus.)
        let mut s = disk();
        s.attach_empty_cdrom(3);
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 3, &[0, 0, 0, 0, 0, 0]);
        e.read(5);
        assert_eq!(finish(&mut e, &mut s), 2);
        select_atn(&mut e, &mut s, 0, &[0x08, 0, 0, 5, 1, 0]);
        e.read(5);
        e.write(0, 0x00, &mut s);
        e.write(1, 0x02, &mut s);
        e.write(3, 0x90, &mut s);
        let data: Vec<u8> = (0..512).map(|_| e.dma_read()).collect();
        assert!(data.iter().all(|&b| b == 5));
        e.read(5);
        assert_eq!(finish(&mut e, &mut s), 0);
    }

    #[test]
    fn a_target_with_fewer_bytes_than_the_count_ends_the_transfer() {
        // MODE SENSE for a page the drive does not have: 12 bytes against a
        // count of 36. The last byte read ends the DMA transfer with a bus
        // service interrupt in the status phase, the count not at zero.
        let mut s = Ncr5380::default();
        s.attach_cdrom(3, vec![7u8; 4 * 2048]);
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 3, &[0x1A, 0, 0x02, 0, 36, 0]);
        e.read(5);
        e.write(0, 36, &mut s);
        e.write(1, 0, &mut s);
        e.write(3, 0x90, &mut s);
        for i in 0..12 {
            assert!(e.drq(), "byte {i}");
            e.dma_read();
        }
        assert!(!e.drq());
        let st = e.read(4);
        assert_eq!(st & 7, PH_STATUS);
        assert_eq!(st & ST_TC, 0, "the count did not run out");
        assert_eq!(e.read(5), INT_BUS_SERVICE);
        assert_eq!(finish(&mut e, &mut s), 0);
    }

    #[test]
    fn a_read_cut_short_is_drained_and_its_status_read() {
        // The Quadra's ROM reads 512 bytes of a CD-ROM drive's 2048-byte
        // block through the DMA port, then takes the rest off the bus one
        // Transfer Information a byte, each answered by a bus service
        // interrupt without function complete, and never reads the FIFO.
        // The status it then asks for is the first byte it reads.
        let mut s = Ncr5380::default();
        s.attach_cdrom(3, vec![7u8; 8 * 512]);
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 3, &[0x08, 0, 0, 0, 4, 0]);
        e.read(5);
        e.write(0, 0, &mut s);
        e.write(1, 2, &mut s);
        e.write(3, 0x90, &mut s);
        for _ in 0..512 {
            assert_eq!(e.dma_read(), 7);
        }
        assert_eq!(e.read(4) & 7, PH_DATA_IN, "the target has more");
        assert_eq!(e.read(5), INT_BUS_SERVICE, "the count ran out");
        let mut drained = 0;
        while e.read(4) & 7 == PH_DATA_IN {
            e.write(3, 0x10, &mut s);
            assert_eq!(e.read(5) & 0x30, INT_BUS_SERVICE, "byte {drained}");
            drained += 1;
        }
        assert_eq!(drained, 3 * 512);
        assert_eq!(e.read(4) & 7, PH_STATUS);
        e.write(3, 0x11, &mut s);
        assert_eq!(e.read(5), INT_FUNC_DONE);
        assert_eq!((e.read(2), e.read(2)), (0, 0), "status, then the message");
    }

    #[test]
    fn transfer_pad_takes_the_counts_worth_of_data_off_the_bus() {
        let mut s = disk();
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 0, &[0x08, 0, 0, 5, 1, 0]);
        e.read(5);
        e.write(0, 0, &mut s);
        e.write(1, 1, &mut s);
        e.write(3, 0x90, &mut s);
        for _ in 0..256 {
            assert_eq!(e.dma_read(), 5);
        }
        e.read(5);
        // Pad 200 bytes: 56 are left; pad those and the data phase is over.
        e.write(0, 200, &mut s);
        e.write(1, 0, &mut s);
        e.write(3, 0x98, &mut s);
        assert_eq!(e.read(5), INT_BUS_SERVICE);
        assert_eq!(e.read(4) & 7, PH_DATA_IN);
        e.write(0, 56, &mut s);
        e.write(3, 0x98, &mut s);
        assert_eq!(e.read(5), INT_BUS_SERVICE);
        assert_eq!(e.read(4) & 7, PH_STATUS);
        assert_eq!(finish(&mut e, &mut s), 0);

        // Out: a write's block padded with zero bytes.
        select_atn(&mut e, &mut s, 0, &[0x0A, 0, 0, 3, 1, 0]);
        e.read(5);
        e.write(0, 0, &mut s);
        e.write(1, 2, &mut s);
        e.write(3, 0x98, &mut s);
        assert_eq!(e.read(4) & 7, PH_STATUS);
        assert!(s.disk().unwrap()[3 * 512..4 * 512].iter().all(|&b| b == 0));
    }

    #[test]
    fn command_bytes_put_in_the_fifo_after_a_plain_select_wait_for_transfer_information() {
        // A select without DMA and without the command leaves the target
        // asking for it. The bytes then written to the FIFO go out with
        // Transfer Information, not as they are written: the Quadra's ROM
        // pads a command it gave up on this way, and a command run at the
        // sixth write had its status phase taken by that Transfer
        // Information.
        let mut s = disk();
        let mut e = Ncr53c96::new();
        e.write(4, 0, &mut s);
        e.write(3, 0x41, &mut s);
        assert_eq!(e.read(4) & 7, PH_COMMAND);
        assert_eq!(e.read(5), 0x18);
        for b in [0x08u8, 0, 0, 5, 1, 0] {
            e.write(2, b, &mut s);
        }
        assert_eq!(e.read(4) & 7, PH_COMMAND, "nothing has gone out");
        assert!(!e.irq());
        e.write(3, 0x10, &mut s);
        assert_eq!(e.read(4) & 7, PH_DATA_IN);
        assert_eq!(e.read(5), 0x18);
        e.write(0, 0, &mut s);
        e.write(1, 2, &mut s);
        e.write(3, 0x90, &mut s);
        assert!((0..512).all(|_| e.dma_read() == 5));
        e.read(5);
        assert_eq!(finish(&mut e, &mut s), 0);
    }

    #[test]
    fn the_last_bytes_of_a_short_answer_interrupt_before_they_are_read() {
        // READ TOC's 20 bytes against a larger count: the Quadra's ROM waits
        // for the interrupt of the phase change with the last bytes still in
        // the FIFO, then reads them.
        let mut s = Ncr5380::default();
        s.attach_cdrom(3, vec![7u8; 4 * 2048]);
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 3, &[0x1A, 0, 0x02, 0, 36, 0]);
        e.read(5);
        e.write(0, 36, &mut s);
        e.write(1, 0, &mut s);
        e.write(3, 0x90, &mut s);
        assert!(e.irq(), "the target's 12 bytes are all in the FIFO");
        assert_eq!(e.read(5), INT_BUS_SERVICE);
        assert!(e.drq(), "and wait there");
        for _ in 0..12 {
            e.dma_read();
        }
        assert!(!e.drq() && !e.irq(), "no second interrupt");
        assert_eq!(finish(&mut e, &mut s), 0);
    }

    #[test]
    fn a_cd_rom_answers_through_the_same_path() {
        let mut s = Ncr5380::default();
        s.attach_cdrom(3, vec![7u8; 4 * 2048]);
        let mut e = Ncr53c96::new();
        select_atn(&mut e, &mut s, 3, &[0x12, 0, 0, 0, 36, 0]);
        e.read(5);
        e.write(0, 36, &mut s);
        e.write(1, 0, &mut s);
        e.write(3, 0x90, &mut s);
        let d: Vec<u8> = (0..36).map(|_| e.dma_read()).collect();
        assert_eq!(d[0], 5, "CD-ROM");
    }
}
