//! The PC-style floppy disk controller that Open Firmware reports as
//! `fdc` (`pex,fdc`, model `NSM,M765A`): an 82077/PC87308-compatible MFM
//! controller at Heathrow `+0x15000` with its DBDMA channel at `+0x8100`
//! (interrupts 19 and 1). The Mac OS ROM drives it with Apple's "MFM
//! Floppy Driver" (`DRVR` `MFMFloppy`). It reads and writes MFM disks only:
//! 1.44 MB (500 kbit/s, 18 sectors a track) and 720 KB (250 kbit/s, 9),
//! not 800 KB GCR disks, which need a SWIM.
//!
//! Registers are 16 bytes apart (`reg n` at `n * 0x10`): 0 SRA, 1 SRB
//! (PS/2 status, read-only), 2 DOR (drive select bits 1-0, !RESET bit 2,
//! DMA gate bit 3, motor enables bits 7-4), 3 TDR, 4 MSR (read: RQM bit 7,
//! DIO bit 6 = data to the host, NDMA bit 5 = a non-DMA execution phase,
//! CB bit 4 busy, drive busy bits 3-0) / DSR (write: software reset bit 7,
//! power down bit 6, data rate bits 1-0), 5 FIFO, 7 DIR (read: bit 7 = no
//! disk) / CCR (write: data rate).
//!
//! What the Mac OS driver needs, found by running it: (1) the drive is
//! unit 1 (`US` = 1 in every command, DOR `$2D` = motor B and drive 1
//! while it works); (2) it polls DIR bit 7 with no drive selected and no
//! motor on (DOR `$0C`) and takes 0 for a disk in the drive, so DIR is the
//! drive's disk-in-place line, not the 82077's latched change bit (which
//! reads 1 after an insertion until a step, and left the driver waiting
//! for ever); (3) it sizes the track by READ IDs until the sector numbers
//! wrap, so each READ ID returns the next header under the head; (4) it
//! starts its DBDMA program (one INPUT_LAST or OUTPUT_LAST descriptor of
//! the bytes it wants, interrupt always) before the command, and the
//! controller ends the command when that descriptor's count is used up:
//! terminal count ([`DmaDevice::dma_terminal_count`]); the channel must
//! wait, not complete the descriptor, while no transfer has begun.
//!
//! Commands: SPECIFY (ND bit chooses PIO), SENSE DRIVE STATUS, RECALIBRATE,
//! SENSE INTERRUPT STATUS (four drive reports after a reset), SEEK,
//! READ ID, READ DATA, WRITE DATA, FORMAT TRACK (writes the fill byte),
//! VERSION (`$90`), CONFIGURE, LOCK/UNLOCK, DUMPREG, PERPENDICULAR MODE;
//! anything else answers "invalid" (`$80`). Data moves through the DBDMA
//! channel ([`DmaDevice`]) or, in PIO mode, through the FIFO register.
//! A transfer runs from the given sector to the end-of-track sector (on
//! both heads with MT) and ends normally there.

use std::collections::VecDeque;

use crate::dbdma::DmaDevice;

/// A floppy disk image (MFM): 512-byte sectors, two heads.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Disk {
    pub data: Vec<u8>,
    pub sectors: u8,
    pub cylinders: u8,
    pub write_protected: bool,
    /// Written since inserted (for whoever keeps the image).
    pub dirty: bool,
}

impl Disk {
    /// An image of a known MFM size: 1,474,560 bytes (1.44 MB: 80
    /// cylinders, 18 sectors) or 737,280 (720 KB: 80 cylinders, 9 sectors).
    pub fn new(data: Vec<u8>, write_protected: bool) -> Option<Disk> {
        let sectors = match data.len() {
            1_474_560 => 18,
            737_280 => 9,
            _ => return None,
        };
        Some(Disk {
            data,
            sectors,
            cylinders: 80,
            write_protected,
            dirty: false,
        })
    }

    fn offset(&self, c: u8, h: u8, r: u8) -> Option<usize> {
        if c >= self.cylinders || h > 1 || r == 0 || r > self.sectors {
            return None;
        }
        let lba =
            (usize::from(c) * 2 + usize::from(h)) * usize::from(self.sectors) + usize::from(r - 1);
        Some(lba * 512)
    }

    /// The data rate the disk is written at (DSR/CCR code: 0 = 500 kbit/s,
    /// 2 = 250 kbit/s).
    fn rate(&self) -> u8 {
        if self.sectors == 18 {
            0
        } else {
            2
        }
    }
}

/// Main status register bits.
pub mod msr {
    pub const RQM: u8 = 0x80;
    pub const DIO: u8 = 0x40;
    pub const NDMA: u8 = 0x20;
    pub const BUSY: u8 = 0x10;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Phase {
    /// Waiting for (more) command bytes.
    #[default]
    Command,
    /// Moving data (DMA or PIO).
    Execution,
    /// Result bytes for the host.
    Result,
}

/// A data transfer in progress.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Transfer {
    write: bool,
    drive: u8,
    /// The command's C, H, R, N and end-of-track sector.
    c: u8,
    h: u8,
    r: u8,
    eot: u8,
    multi_track: bool,
    /// Where each sector of the buffer goes on the disk (write) and the
    /// data (read: all of it; write: what arrived so far).
    places: Vec<usize>,
    buf: Vec<u8>,
    pos: usize,
    /// FORMAT TRACK: the fill byte; the host sends 4 bytes per sector.
    format: Option<u8>,
}

/// The controller.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Fdc {
    dor: u8,
    dsr: u8,
    /// The data rate (0 = 500, 1 = 300, 2 = 250 kbit/s), from the DSR or
    /// the CCR, whichever was written last.
    rate: u8,
    specify: [u8; 2],
    config: [u8; 3],
    perpendicular: u8,
    locked: bool,
    phase: Phase,
    cmd: Vec<u8>,
    result: VecDeque<u8>,
    xfer: Option<Transfer>,
    /// Interrupt line (level).
    irq: bool,
    /// A DMA transfer has ended (until the channel is started again or a
    /// new transfer begins): a descriptor still waiting for data completes
    /// with its residual count. Before a command the channel waits.
    ended: bool,
    /// SENSE INTERRUPT STATUS reports waiting: (ST0, present cylinder).
    pending: VecDeque<(u8, u8)>,
    /// Present cylinder of each drive.
    pcn: [u8; 2],
    /// The sector that comes under the head next (the disk turns: each
    /// READ ID sees the following header).
    angle: u8,
    /// The drives (0 = internal).
    pub drives: [Option<Disk>; 2],
    /// Diagnostics: commands (with their parameters), result phases
    /// (`EE` + the bytes), DOR (`D0` + value), DSR (`D4`) and CCR (`C7`)
    /// writes and reads of the other registers (`A0 | n` + value).
    #[serde(skip)]
    pub log: Vec<Vec<u8>>,
    /// Sectors read and written.
    pub sectors_read: u64,
    pub sectors_written: u64,
}

impl Fdc {
    pub fn new() -> Fdc {
        Fdc {
            dor: 0,
            config: [0, 0x20, 0],
            ..Fdc::default()
        }
    }

    /// Put a disk in drive `n` (0 or 1).
    pub fn insert(&mut self, n: usize, disk: Disk) {
        self.drives[n & 1] = Some(disk);
    }

    /// Take the disk out of drive `n`.
    pub fn eject(&mut self, n: usize) -> Option<Disk> {
        self.drives[n & 1].take()
    }

    pub fn irq(&self) -> bool {
        self.irq
    }

    fn dma(&self) -> bool {
        self.specify[1] & 1 == 0
    }

    fn reset(&mut self) {
        self.phase = Phase::Command;
        self.cmd.clear();
        self.result.clear();
        self.xfer = None;
        self.pending.clear();
        if !self.locked {
            self.config = [0, 0x20, 0];
        }
        self.perpendicular = 0;
        // After a reset the controller interrupts and reports "ready
        // changed" for each of the four drive positions.
        for d in 0..4u8 {
            self.pending.push_back((0xC0 | d, 0));
        }
        self.irq = true;
    }

    /// The main status register.
    fn msr(&self) -> u8 {
        match self.phase {
            Phase::Command => msr::RQM | if self.cmd.is_empty() { 0 } else { msr::BUSY },
            Phase::Result => msr::RQM | msr::DIO | msr::BUSY,
            Phase::Execution => {
                let x = self.xfer.as_ref();
                if self.dma() {
                    msr::BUSY
                } else {
                    // PIO: a byte is ready to read, or wanted.
                    let write = x.is_some_and(|x| x.write);
                    msr::RQM | msr::NDMA | msr::BUSY | if write { 0 } else { msr::DIO }
                }
            }
        }
    }

    /// Read register `n` (0-7).
    pub fn read(&mut self, n: u32) -> u8 {
        let v = self.read_reg(n);
        if !matches!(n & 7, 4 | 5) && self.log.len() < 4096 {
            let e = vec![0xA0 | (n & 7) as u8, v];
            if self.log.last() != Some(&e) {
                self.log.push(e);
            }
        }
        v
    }

    fn read_reg(&mut self, n: u32) -> u8 {
        match n & 7 {
            0 => 0,
            1 => 0xC0,
            2 => self.dor,
            3 => 0,
            4 => self.msr(),
            5 => self.read_fifo(),
            // DIR bit 7: no disk. The Mac OS driver polls it with no drive
            // selected and no motor on (DOR `$0C`) and takes 0 for a disk
            // in the drive, so it is the drive's disk-in-place signal, not
            // the 82077's latched change line (which reads 1 after an
            // insertion until a step, and stopped the driver).
            7 => u8::from(self.drives.iter().all(Option::is_none)) << 7,
            _ => 0,
        }
    }

    /// Write register `n` (0-7).
    pub fn write(&mut self, n: u32, v: u8) {
        match n & 7 {
            2 => {
                if self.log.len() < 4096 && self.log.last() != Some(&vec![0xD0, v]) {
                    self.log.push(vec![0xD0, v]);
                }
                let was_reset = self.dor & 4 == 0;
                self.dor = v;
                if v & 4 == 0 {
                    // Held in reset.
                    self.phase = Phase::Command;
                    self.cmd.clear();
                    self.result.clear();
                    self.xfer = None;
                    self.irq = false;
                } else if was_reset {
                    self.reset();
                }
            }
            4 => {
                if self.log.len() < 4096 {
                    self.log.push(vec![0xD4, v]);
                }
                self.dsr = v & 0x7F;
                self.rate = v & 3;
                if v & 0x80 != 0 {
                    self.reset();
                }
            }
            5 => self.write_fifo(v),
            7 => {
                if self.log.len() < 4096 && self.log.last() != Some(&vec![0xC7, v]) {
                    self.log.push(vec![0xC7, v]);
                }
                self.rate = v & 3;
            }
            _ => {}
        }
    }

    fn read_fifo(&mut self) -> u8 {
        match self.phase {
            Phase::Result => {
                let v = self.result.pop_front().unwrap_or(0);
                if self.result.is_empty() {
                    self.phase = Phase::Command;
                }
                v
            }
            Phase::Execution if !self.dma() => {
                let mut b = [0u8];
                if self.pio_read(&mut b) == 1 {
                    b[0]
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    fn write_fifo(&mut self, v: u8) {
        match self.phase {
            Phase::Command => {
                self.cmd.push(v);
                if let Some(need) = Self::length(self.cmd[0]) {
                    if self.cmd.len() >= need {
                        let cmd = std::mem::take(&mut self.cmd);
                        self.execute(&cmd);
                    }
                }
            }
            Phase::Execution if !self.dma() => {
                self.pio_write(&[v]);
            }
            _ => {}
        }
    }

    /// Bytes in a command (with its parameters), or `None` while more of
    /// the first byte is needed (never).
    fn length(op: u8) -> Option<usize> {
        Some(match op & 0x1F {
            0x03 => 3,               // SPECIFY
            0x04 => 2,               // SENSE DRIVE STATUS
            0x07 => 2,               // RECALIBRATE
            0x08 => 1,               // SENSE INTERRUPT STATUS
            0x0F => 3,               // SEEK
            0x0A => 2,               // READ ID
            0x06 | 0x05 | 0x02 => 9, // READ, WRITE, READ TRACK
            0x0C | 0x09 => 9,        // READ / WRITE DELETED DATA
            0x0D => 6,               // FORMAT TRACK
            0x10 => 1,               // VERSION
            0x13 => 4,               // CONFIGURE
            0x14 => 1,               // LOCK / UNLOCK
            0x0E => 1,               // DUMPREG
            0x12 => 2,               // PERPENDICULAR MODE
            _ => 1,
        })
    }

    fn finish(&mut self, results: &[u8], interrupt: bool) {
        if !results.is_empty() && self.log.len() < 4096 {
            self.log.push([&[0xEE], results].concat());
        }
        self.result = results.iter().copied().collect();
        self.phase = if self.result.is_empty() {
            Phase::Command
        } else {
            Phase::Result
        };
        if interrupt {
            self.irq = true;
        }
    }

    /// The disk in `drive` if it can be read at the current data rate.
    fn medium(&self, drive: usize) -> Option<&Disk> {
        let disk = self.drives[drive].as_ref()?;
        (disk.rate() == self.rate).then_some(disk)
    }

    fn execute(&mut self, cmd: &[u8]) {
        if self.log.len() < 4096 {
            self.log.push(cmd.to_vec());
        }
        let op = cmd[0];
        let arg = |i: usize| cmd.get(i).copied().unwrap_or(0);
        let drive = usize::from(arg(1) & 1);
        let head = (arg(1) >> 2) & 1;
        match op & 0x1F {
            0x03 => {
                self.specify = [arg(1), arg(2)];
                self.finish(&[], false);
            }
            0x04 => {
                let mut st3 = (head << 2) | drive as u8 | 0x20 | 0x08;
                if self.pcn[drive] == 0 {
                    st3 |= 0x10;
                }
                if self.drives[drive]
                    .as_ref()
                    .is_none_or(|d| d.write_protected)
                {
                    st3 |= 0x40;
                }
                self.finish(&[st3], false);
            }
            0x07 => self.seek_to(drive, 0),
            0x0F => self.seek_to(drive, arg(2)),
            0x08 => {
                let r = match self.pending.pop_front() {
                    Some((st0, pcn)) => vec![st0, pcn],
                    None => vec![0x80],
                };
                if self.pending.is_empty() {
                    self.irq = false;
                }
                self.finish(&r, false);
            }
            0x0A => {
                // READ ID: the next sector header under the head.
                let st0 = (head << 2) | drive as u8;
                match self.medium(drive) {
                    Some(d) => {
                        let n = d.sectors;
                        let c = self.pcn[drive];
                        self.angle = self.angle % n + 1;
                        self.finish(&[st0, 0, 0, c, head, self.angle, 2], true);
                    }
                    None => self.finish(&[st0 | 0x40, 0x01, 0, 0, 0, 0, 0], true),
                }
            }
            0x06 | 0x05 => self.start_transfer(cmd, op & 0x1F == 0x05),
            0x0D => {
                // FORMAT TRACK: N, sectors, gap, fill; then 4 ID bytes per
                // sector from the host.
                let st0 = (head << 2) | drive as u8;
                let c = self.pcn[drive];
                let (count, fill) = (arg(3), arg(5));
                let ok = self.medium(drive).is_some_and(|d| !d.write_protected);
                if !ok {
                    self.finish(&[st0 | 0x40, 0x02, 0, c, head, 1, 2], true);
                    return;
                }
                self.xfer = Some(Transfer {
                    write: true,
                    drive: drive as u8,
                    c,
                    h: head,
                    r: 1,
                    eot: count,
                    multi_track: false,
                    places: Vec::new(),
                    buf: Vec::new(),
                    pos: 0,
                    format: Some(fill),
                });
                self.phase = Phase::Execution;
                self.pio_irq();
            }
            0x10 => self.finish(&[0x90], false),
            0x13 => {
                self.config = [arg(1), arg(2), arg(3)];
                self.finish(&[], false);
            }
            0x14 => {
                self.locked = op & 0x80 != 0;
                self.finish(&[u8::from(self.locked) << 4], false);
            }
            0x0E => {
                let r = [
                    self.pcn[0],
                    self.pcn[1],
                    0,
                    0,
                    self.specify[0],
                    self.specify[1],
                    18,
                    u8::from(self.locked) << 7 | self.perpendicular,
                    self.config[1],
                    self.config[2],
                ];
                self.finish(&r, false);
            }
            0x12 => {
                self.perpendicular = arg(1) & 0x3F;
                self.finish(&[], false);
            }
            _ => self.finish(&[0x80], false),
        }
    }

    fn seek_to(&mut self, drive: usize, cylinder: u8) {
        let max = self.drives[drive].as_ref().map_or(80, |d| d.cylinders);
        self.pcn[drive] = cylinder.min(max - 1);
        // Seek end (and equipment check when RECALIBRATE found no track
        // 0, which cannot happen here).
        self.pending
            .push_back((0x20 | drive as u8, self.pcn[drive]));
        self.finish(&[], true);
    }

    /// READ DATA / WRITE DATA: HD/US, C, H, R, N, EOT, GPL, DTL.
    fn start_transfer(&mut self, cmd: &[u8], write: bool) {
        let arg = |i: usize| cmd[i];
        let drive = usize::from(arg(1) & 1);
        let (c, h, r, n, eot) = (arg(2), arg(3), arg(4), arg(5), arg(6));
        let st0 = ((arg(1) >> 2) & 1) << 2 | drive as u8;
        let multi_track = cmd[0] & 0x80 != 0;
        let Some(disk) = self.medium(drive) else {
            // No disk (or the wrong data rate): no address mark found.
            self.finish(&[st0 | 0x40, 0x01, 0, c, h, r, n], true);
            return;
        };
        if write && disk.write_protected {
            self.finish(&[st0 | 0x40, 0x02, 0, c, h, r, n], true);
            return;
        }
        // The sectors from R to EOT on this head, then (MT) on the other.
        let mut places = Vec::new();
        let mut head = h;
        let mut sector = r;
        loop {
            match disk.offset(c, head, sector) {
                Some(o) if n == 2 => places.push(o),
                _ => break,
            }
            if sector >= eot {
                if multi_track && head == 0 {
                    head = 1;
                    sector = 1;
                    continue;
                }
                break;
            }
            sector += 1;
        }
        if places.is_empty() {
            // The sector is not on the track: no data.
            self.finish(&[st0 | 0x40, 0x04, 0, c, h, r, n], true);
            return;
        }
        let buf = if write {
            Vec::with_capacity(places.len() * 512)
        } else {
            places
                .iter()
                .flat_map(|o| disk.data[*o..*o + 512].iter().copied())
                .collect()
        };
        self.ended = false;
        self.xfer = Some(Transfer {
            write,
            drive: drive as u8,
            c,
            h,
            r,
            eot,
            multi_track,
            places,
            buf,
            pos: 0,
            format: None,
        });
        self.phase = Phase::Execution;
        self.pio_irq();
    }

    /// In PIO mode the controller interrupts when it wants the host to move
    /// a byte (polled drivers just watch RQM).
    fn pio_irq(&mut self) {
        if !self.dma() {
            self.irq = true;
        }
    }

    /// Terminal count: the host has moved all it wanted. A read or write
    /// ends normally after the whole sectors moved so far.
    pub fn terminal_count(&mut self) {
        if self.phase != Phase::Execution {
            return;
        }
        if let Some(x) = self.xfer.as_mut().filter(|x| x.format.is_none()) {
            let whole = if x.write { x.buf.len() } else { x.pos } / 512;
            x.places.truncate(whole.max(1));
            x.buf.truncate(x.places.len() * 512);
            x.pos = x.buf.len();
        }
        self.complete();
    }

    /// The end of a data transfer: write back, the result phase.
    fn complete(&mut self) {
        let Some(x) = self.xfer.take() else {
            return;
        };
        self.ended = true;
        let drive = usize::from(x.drive);
        let st0 = x.h << 2 | x.drive;
        if let Some(fill) = x.format {
            if let Some(d) = self.drives[drive].as_mut() {
                for r in 1..=x.eot.min(d.sectors) {
                    if let Some(o) = d.offset(x.c, x.h, r) {
                        d.data[o..o + 512].fill(fill);
                    }
                }
                d.dirty = true;
            }
            self.finish(&[st0, 0, 0, x.c, x.h, x.eot, 2], true);
            return;
        }
        let sectors = x.places.len() as u64;
        if x.write && x.buf.len() < x.places.len() * 512 {
            // Ended before the first whole sector arrived: nothing written.
            self.finish(&[st0 | 0x40, 0x10, 0, x.c, x.h, x.r, 2], true);
            return;
        }
        if x.write {
            if let Some(d) = self.drives[drive].as_mut() {
                for (k, o) in x.places.iter().enumerate() {
                    let chunk = &x.buf[k * 512..(k + 1) * 512];
                    d.data[*o..*o + 512].copy_from_slice(chunk);
                }
                d.dirty = true;
            }
            self.sectors_written += sectors;
        } else {
            self.sectors_read += sectors;
        }
        // The address after the last sector moved.
        let (h, r) = if x.multi_track && x.h == 0 && sectors > u64::from(x.eot - x.r + 1) {
            (1, (sectors - u64::from(x.eot - x.r + 1)) as u8 + 1)
        } else {
            (x.h, x.r + sectors as u8)
        };
        let (c, r) = if r > x.eot { (x.c + 1, 1) } else { (x.c, r) };
        self.finish(&[st0, 0, 0, c, h, r, 2], true);
    }

    fn pio_read(&mut self, out: &mut [u8]) -> usize {
        let Some(x) = self.xfer.as_mut().filter(|x| !x.write) else {
            return 0;
        };
        let n = out.len().min(x.buf.len() - x.pos);
        out[..n].copy_from_slice(&x.buf[x.pos..x.pos + n]);
        x.pos += n;
        if x.pos == x.buf.len() {
            self.complete();
        }
        n
    }

    fn pio_write(&mut self, data: &[u8]) -> usize {
        let Some(x) = self.xfer.as_mut().filter(|x| x.write) else {
            return 0;
        };
        let want = match x.format {
            Some(_) => usize::from(x.eot) * 4,
            None => x.places.len() * 512,
        };
        let n = data.len().min(want - x.buf.len());
        x.buf.extend_from_slice(&data[..n]);
        if x.buf.len() == want {
            self.complete();
        }
        n
    }
}

impl DmaDevice for Fdc {
    fn dma_read(&mut self, buf: &mut [u8]) -> usize {
        if self.phase != Phase::Execution || !self.dma() {
            return 0;
        }
        self.pio_read(buf)
    }

    fn dma_write(&mut self, buf: &[u8]) -> usize {
        if self.phase != Phase::Execution || !self.dma() {
            return 0;
        }
        self.pio_write(buf)
    }

    fn dma_done(&self) -> bool {
        self.ended
    }

    fn dma_start(&mut self) {
        self.ended = false;
    }

    fn dma_terminal_count(&mut self) {
        self.terminal_count();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(f: &mut Fdc, bytes: &[u8]) -> Vec<u8> {
        for b in bytes {
            assert!(f.read(4) & msr::RQM != 0, "ready for {b:02x}");
            assert_eq!(f.read(4) & msr::DIO, 0, "takes bytes");
            f.write(5, *b);
        }
        results(f)
    }

    fn results(f: &mut Fdc) -> Vec<u8> {
        let mut r = Vec::new();
        while f.read(4) & (msr::RQM | msr::DIO) == msr::RQM | msr::DIO && r.len() < 16 {
            r.push(f.read(5));
        }
        r
    }

    fn image() -> Vec<u8> {
        (0..1_474_560u32)
            .map(|i| (i / 512) as u8 ^ (i % 512) as u8)
            .collect()
    }

    fn controller() -> Fdc {
        let mut f = Fdc::new();
        f.insert(0, Disk::new(image(), false).unwrap());
        // Out of reset: four drive reports.
        f.write(2, 0x1C);
        assert!(f.irq());
        for d in 0..4 {
            assert_eq!(command(&mut f, &[0x08]), vec![0xC0 | d, 0]);
        }
        assert!(!f.irq());
        f
    }

    #[test]
    fn reset_version_and_seek_report_through_sense_interrupt() {
        let mut f = controller();
        assert_eq!(command(&mut f, &[0x10]), vec![0x90]);
        assert_eq!(command(&mut f, &[0x03, 0xDF, 0x02]), vec![]);
        assert_eq!(f.read(7) & 0x80, 0, "a disk in the drive");
        assert_eq!(command(&mut f, &[0x0F, 0x00, 5]), vec![]);
        assert!(f.irq());
        assert_eq!(command(&mut f, &[0x08]), vec![0x20, 5]);
        assert_eq!(command(&mut f, &[0x07, 0x00]), vec![]);
        assert_eq!(command(&mut f, &[0x08]), vec![0x20, 0]);
        assert_eq!(command(&mut f, &[0x08]), vec![0x80], "nothing pending");
        // Track 0, two-sided, ready, not protected.
        assert_eq!(command(&mut f, &[0x04, 0x00]), vec![0x38]);
        assert_eq!(command(&mut f, &[0x1F]), vec![0x80], "invalid");
    }

    #[test]
    fn sectors_move_by_dma_from_r_to_the_end_of_track_on_both_heads() {
        let mut f = controller();
        command(&mut f, &[0x03, 0xDF, 0x02]); // DMA mode
        f.write(7, 0); // 500 kbit/s
        f.dma_start();
        assert!(!f.dma_done(), "a channel started before the command waits");
        // MT MFM READ: drive 0, C 2, H 0, R 17, N 2, EOT 18.
        assert_eq!(
            command(&mut f, &[0xC6, 0x00, 2, 0, 17, 2, 18, 0x1B, 0xFF]),
            vec![]
        );
        assert_eq!(f.read(4) & msr::RQM, 0, "DMA: no host bytes");
        let mut got = vec![0u8; 20 * 512];
        let mut at = 0;
        while at < got.len() {
            let n = f.dma_read(&mut got[at..(at + 700).min(20 * 512)]);
            assert!(n > 0);
            at += n;
        }
        assert!(f.dma_done(), "the transfer ended");
        let img = image();
        // Sectors 17, 18 of head 0, then 1, 2 of head 1, cylinder 2.
        let lba = |h: usize, r: usize| (2 * 2 + h) * 18 + r - 1;
        let want: Vec<u8> = [lba(0, 17), lba(0, 18), lba(1, 1), lba(1, 2)]
            .iter()
            .flat_map(|l| img[l * 512..(l + 1) * 512].iter().copied())
            .collect();
        assert_eq!(&got[..4 * 512], &want[..]);
        assert!(f.irq());
        let r = results(&mut f);
        assert_eq!(r.len(), 7);
        assert_eq!(r[0] & 0xC0, 0, "normal termination: {r:02x?}");
        assert_eq!(f.sectors_read, 20, "17-18 on head 0 and 1-18 on head 1");
        // WRITE one sector and read it back in PIO mode.
        command(&mut f, &[0x03, 0xDF, 0x03]); // ND: PIO
        command(&mut f, &[0x45, 0x00, 3, 0, 4, 2, 4, 0x1B, 0xFF]);
        for k in 0..512u32 {
            assert_eq!(
                f.read(4) & (msr::RQM | msr::NDMA | msr::DIO),
                msr::RQM | msr::NDMA
            );
            f.write(5, (k * 7) as u8);
        }
        assert_eq!(results(&mut f)[0] & 0xC0, 0);
        assert!(f.drives[0].as_ref().unwrap().dirty);
        for b in [0x46, 0x00, 3, 0, 4, 2, 4, 0x1B, 0xFF] {
            f.write(5, b);
        }
        let back: Vec<u8> = (0..512).map(|_| f.read(5)).collect();
        assert_eq!(back, (0..512u32).map(|k| (k * 7) as u8).collect::<Vec<_>>());
        results(&mut f);
    }

    #[test]
    fn no_disk_or_the_wrong_rate_finds_no_address_mark() {
        let mut f = controller();
        command(&mut f, &[0x03, 0xDF, 0x02]);
        f.write(7, 2); // 250 kbit/s: a 1.44 MB disk is not readable
        let r = command(&mut f, &[0x46, 0x00, 0, 0, 1, 2, 18, 0x1B, 0xFF]);
        assert_eq!((r[0] & 0xC0, r[1]), (0x40, 0x01));
        f.eject(0);
        f.write(7, 0);
        let r = command(&mut f, &[0x4A, 0x00]);
        assert_eq!(r[0] & 0xC0, 0x40);
        assert_eq!(f.read(7) & 0x80, 0x80, "no disk");
        assert!(
            Disk::new(vec![0; 819_200], false).is_none(),
            "800K GCR is not MFM"
        );
    }
}
