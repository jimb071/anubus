//! KeyLargo's three ATA cells and their DBDMA channels, built from the Beige
//! G3's devices (`mac_devices::ata::AtaChannel`, `mac_devices::dbdma::Channel`); what
//! is here is only the glue the G3's `G3Bus::pump_ata` does for Heathrow:
//! the drive is busy for a while after a command, the next PIO block's
//! interrupt comes a moment after the host's access, a DMA transfer's
//! command ends a while after its last byte, and a descriptor's interrupt
//! is a pulse with a width. (Heathrow's clear register has no counterpart
//! here: the OpenPIC takes the channel's interrupt as one edge, gone when
//! the processor acknowledges it.)
//!
//! From Open Firmware 4.2.8f1's device tree:
//!
//! | cell | node          | registers  | DBDMA    | OpenPIC (drive, DMA) | aliases          |
//! |------|---------------|------------|----------|----------------------|------------------|
//! | 0    | `ata-4@1f000` | `+0x1F000` | `+0x8A00`| `0x13`, `0x0B`       | `hd`, `ultra0/1` |
//! | 1    | `ata-3@20000` | `+0x20000` | `+0x8B00`| `0x14`, `0x0C`       | `cd`, `zip`, `ide0/1` |
//! | 2    | `ata-3@21000` | `+0x21000` | `+0x8C00`| `0x15`, `0x0D`       |                  |
//!
//! Registers are 16 bytes apart as on Heathrow (data, error/features,
//! count, LBA low/mid/high, device, status/command; `+0x160` alternate
//! status / device control; `+0x200` the timing register, a little-endian
//! word that is latched; `+0x300` the interrupt register, read only).

use mac_devices::ata::{AtaChannel, Drive};
use mac_devices::ata::{BusyDrive, ATA_COMMAND_CYCLES, ATA_STATUS_CYCLES, ATA_STEP_CYCLES};
use mac_devices::dbdma::Channel;

/// Register windows, as KeyLargo offsets.
pub const CELL_BASE: [u32; 3] = [0x1F000, 0x20000, 0x21000];
/// DBDMA channels, as KeyLargo offsets.
pub const DMA_BASE: [u32; 3] = [0x8A00, 0x8B00, 0x8C00];
/// OpenPIC sources: the drive's and the channel's.
pub const IRQ_DRIVE: [u32; 3] = [0x13, 0x14, 0x15];
pub const IRQ_DMA: [u32; 3] = [0x0B, 0x0C, 0x0D];

/// One cell: the ATA channel, its DBDMA channel and the interrupt glue.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct AtaCell {
    pub ata: AtaChannel,
    pub dma: Channel,
    /// Device cycles the drive is still busy with a command.
    busy: u32,
    /// The host just touched the cell (a new interrupt in answer comes a
    /// moment later).
    step: bool,
    /// The drive's interrupt line as the controller passes it on.
    line: bool,
    /// Device cycles left of the DMA interrupt pulse.
    dma_line: u32,
    /// DMA interrupts raised since the controller last looked: each is an
    /// edge for the OpenPIC, also one that comes while the last pulse is
    /// still up (taken by `KeyLargo::advance`; not saved, as it lives
    /// only until the next device update).
    #[serde(skip)]
    pub dma_edges: u32,
}

impl AtaCell {
    pub fn new() -> AtaCell {
        AtaCell {
            ata: AtaChannel::new(),
            dma: Channel::new(),
            busy: 0,
            step: false,
            line: false,
            dma_line: 0,
            dma_edges: 0,
        }
    }

    /// Attach a drive as unit 0 (master) or 1 (slave).
    pub fn attach(&mut self, unit: usize, drive: Drive) {
        self.ata.attach(unit, drive);
    }

    /// The drive attached as `unit`, if any.
    pub fn drive(&self, unit: usize) -> Option<&Drive> {
        self.ata.drives.get(unit)?.as_ref()
    }

    /// (drive line, DMA line) for the interrupt controller.
    pub fn lines(&self) -> (bool, bool) {
        (self.line, self.dma_line > 0)
    }

    /// Read `size` bytes at offset `o` of the register window.
    pub fn read(&mut self, o: u32, size: u8, ram: &mut [u8]) -> u32 {
        let v = if (0x300..0x304).contains(&o) {
            // The interrupt register: bit 31 the DMA channel's line, bit 30
            // the drive's, a little-endian word. Mac OS X 10.2's driver
            // reads it in its interrupt handler and takes a drive
            // interrupt only when bit 30 is set (without it, IDENTIFY's
            // data was never read and the CD was never found).
            let le = u32::from(self.line) << 30 | u32::from(self.dma_line > 0) << 31;
            le.swap_bytes() >> (8 * (4 - u32::from(size)))
        } else if o >= 0x200 {
            let t = self.ata.timing.swap_bytes();
            t >> (8 * (4 - u32::from(size)))
        } else if o >> 4 == 0 {
            // The data register: as many bytes of the stream as the access
            // is wide, in disk order.
            (0..size).fold(0, |v, _| v << 8 | u32::from(self.ata.read(0)))
        } else {
            u32::from(self.ata.read((o >> 4) as u8)) << (8 * (u32::from(size) - 1))
        };
        self.step = true;
        self.pump(ram);
        v
    }

    /// Write `size` bytes (`v` as a big-endian store holds them) at `o`.
    pub fn write(&mut self, o: u32, v: u32, size: u8, ram: &mut [u8]) {
        if o >= 0x200 {
            // Only the timing register takes writes.
            if size == 4 && o < 0x210 {
                self.ata.timing = v.swap_bytes();
            }
            return;
        }
        let reg = (o >> 4) as u8;
        if reg == 0 {
            for k in (0..size).rev() {
                self.ata.write(0, (v >> (8 * k)) as u8);
            }
        } else {
            self.ata
                .write(reg, (v >> (8 * (u32::from(size) - 1))) as u8);
            if reg == 7 {
                // The command register: the drive goes to work.
                self.busy = ATA_COMMAND_CYCLES;
            }
        }
        self.step = true;
        self.pump(ram);
    }

    /// A DBDMA register read (little-endian word as the processor's load
    /// sees it).
    /// The cell's state (diagnostics): the glue, the DBDMA channel's
    /// status and command pointer, the drive's task file.
    pub fn describe(&mut self) -> String {
        let status = self.dma_read(4).swap_bytes();
        format!(
            "busy {} step {} line {} dma_line {} dma status {:08X} cmdptr {:08X} descriptors {} | {}",
            self.busy,
            self.step,
            self.line,
            self.dma_line,
            status,
            self.dma.command_ptr,
            self.dma.descriptors,
            self.ata.describe()
        )
    }

    pub fn dma_read(&mut self, o: u32) -> u32 {
        self.dma.read(o, &self.ata).swap_bytes()
    }

    pub fn dma_write(&mut self, o: u32, v: u32, ram: &mut [u8]) {
        let le = v.swap_bytes();
        if o == 0 && le & 0x8000_0000 != 0 && le & 0x8000 == 0 {
            // RUN cleared: the channel's interrupt goes away.
            self.dma_line = 0;
        }
        if self.busy > 0 {
            // The drive is still at work: the channel can start, but no
            // data moves yet.
            self.dma.write(o, le, ram, &mut BusyDrive(&mut self.ata));
        } else {
            let waiting = self.ata.irq();
            self.dma.write(o, le, ram, &mut self.ata);
            self.data_moved(waiting);
        }
        self.pump(ram);
    }

    /// Move data and bring the interrupt lines up to date.
    pub fn pump(&mut self, ram: &mut [u8]) {
        if self.busy > 0 {
            if !self.ata.irq() {
                self.line = false;
            }
            self.step = false;
            self.pulse_dma();
            return;
        }
        let waiting = self.ata.irq();
        self.dma.run(ram, &mut self.ata);
        self.data_moved(waiting);
        if self.busy > 0 {
            self.step = false;
            return;
        }
        let level = self.ata.irq();
        if level && !self.line && self.step {
            self.step = false;
            self.busy = ATA_STEP_CYCLES;
            return;
        }
        self.step = false;
        self.line = level;
        self.pulse_dma();
    }

    /// The channel's own interrupt, if a descriptor asked for it.
    fn pulse_dma(&mut self) {
        if std::mem::take(&mut self.dma.irq) {
            self.dma_line = crate::keylargo::DMA_PULSE_CYCLES;
            self.dma_edges += 1;
        }
    }

    /// The channel has just run; `waiting` is whether the drive had its
    /// interrupt up before. If the command ended with the data that moved,
    /// the channel's interrupt is out at once and the drive's comes
    /// [`ATA_STATUS_CYCLES`] later, as on the G3s (see docs/ppc-g3.md,
    /// "Mac OS 8.5 installs").
    fn data_moved(&mut self, waiting: bool) {
        if !waiting && self.ata.irq() {
            self.busy = ATA_STATUS_CYCLES;
            self.pulse_dma();
        }
    }

    /// Advance by `cycles` device cycles.
    pub fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        if self.dma_line > 0 {
            self.dma_line = self.dma_line.saturating_sub(cycles);
        }
        if self.busy > 0 {
            self.busy = self.busy.saturating_sub(cycles);
            if self.busy == 0 {
                self.pump(ram);
            }
        }
    }

    /// RAM the channel wrote since the last call (for the instruction
    /// cache).
    pub fn take_written(&mut self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.dma.wrote)
    }
}

impl Default for AtaCell {
    fn default() -> Self {
        AtaCell::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `+0x300` as the processor's load sees it: the little-endian word's
    /// bits, back in order.
    fn interrupts(c: &mut AtaCell, ram: &mut [u8]) -> u32 {
        c.read(0x300, 4, ram).swap_bytes()
    }

    #[test]
    fn the_interrupt_register_shows_the_drive_line_and_ignores_writes() {
        let mut ram = vec![0; 0x1000];
        let mut c = AtaCell::new();
        c.attach(0, Drive::cdrom(None));
        c.write(0x200, 0x2645_0800, 4, &mut ram);
        assert_eq!(interrupts(&mut c, &mut ram), 0);
        // IDENTIFY PACKET DEVICE: the drive interrupts once it is done.
        c.write(0x60, 0, 1, &mut ram);
        c.write(0x70, 0xA1, 1, &mut ram);
        assert_eq!(interrupts(&mut c, &mut ram), 0, "busy");
        c.advance(ATA_COMMAND_CYCLES, &mut ram);
        assert_eq!(c.lines(), (true, false));
        assert_eq!(interrupts(&mut c, &mut ram), 1 << 30, "the drive's line");
        // Reading the status acknowledges it.
        assert_eq!(c.read(0x70, 1, &mut ram) & 0x08, 0x08, "data ready");
        assert_eq!(interrupts(&mut c, &mut ram), 0);
        // A write to the interrupt register leaves the timing alone.
        c.write(0x300, 0xFFFF_FFFF, 4, &mut ram);
        assert_eq!(c.read(0x200, 4, &mut ram), 0x2645_0800);
    }

    // ---- the write path, end to end -----------------------------------------

    use mac_devices::dbdma::cmd;
    use std::collections::BTreeMap;

    const SECTOR: usize = 512;
    /// Where the tests put their DBDMA program and their data in RAM.
    const PROGRAM: usize = 0x1000;
    const BUFFER: usize = 0x1_0000;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn set(c: &mut AtaCell, ram: &mut [u8], reg: u32, v: u8) {
        c.write(reg << 4, u32::from(v), 1, ram);
    }

    /// The task file of a read or write of `n` sectors at `lba`, then the
    /// command. 48-bit commands take the high bytes first.
    fn task_file(c: &mut AtaCell, ram: &mut [u8], lba: u64, n: usize, ext: bool, command: u8) {
        if ext {
            set(c, ram, 2, (n >> 8) as u8);
            set(c, ram, 3, (lba >> 24) as u8);
            set(c, ram, 4, (lba >> 32) as u8);
            set(c, ram, 5, (lba >> 40) as u8);
            set(c, ram, 6, 0x40);
        } else {
            set(c, ram, 6, 0xE0 | ((lba >> 24) & 0x0F) as u8);
        }
        set(c, ram, 2, n as u8);
        set(c, ram, 3, lba as u8);
        set(c, ram, 4, (lba >> 8) as u8);
        set(c, ram, 5, (lba >> 16) as u8);
        set(c, ram, 7, command);
    }

    /// Run the drive until it interrupts; its status (which acknowledges).
    fn finish(c: &mut AtaCell, ram: &mut [u8]) -> u8 {
        for _ in 0..1000 {
            if c.lines().0 {
                break;
            }
            c.advance(100, ram);
        }
        assert!(c.lines().0, "the drive interrupts");
        c.read(0x70, 1, ram) as u8
    }

    /// A DBDMA program moving `len` bytes at `BUFFER` (in or out) in
    /// descriptors of random sizes, then STOP; the channel is started
    /// before the command is written, as Mac OS X's driver does.
    fn start_dma(c: &mut AtaCell, ram: &mut [u8], rng: &mut Rng, len: usize, input: bool) {
        let mut at = PROGRAM;
        let mut done = 0;
        while done < len {
            let piece = (len - done).min(1 + rng.below(0xFFFF) as usize);
            let last = done + piece == len;
            let op = match (input, last) {
                (false, false) => cmd::OUTPUT_MORE,
                (false, true) => cmd::OUTPUT_LAST,
                (true, false) => cmd::INPUT_MORE,
                (true, true) => cmd::INPUT_LAST,
            };
            let d = &mut ram[at..at + 16];
            d.fill(0);
            d[0..2].copy_from_slice(&(piece as u16).to_le_bytes());
            d[2..4].copy_from_slice(&(op << 12).to_le_bytes());
            d[4..8].copy_from_slice(&((BUFFER + done) as u32).to_le_bytes());
            at += 16;
            done += piece;
        }
        ram[at..at + 16].fill(0);
        ram[at + 2..at + 4].copy_from_slice(&(cmd::STOP << 12).to_le_bytes());
        c.dma_write(0x0C, (PROGRAM as u32).swap_bytes(), ram);
        c.dma_write(0, 0x8000_8000u32.swap_bytes(), ram);
    }

    fn stop_dma(c: &mut AtaCell, ram: &mut [u8]) {
        c.dma_write(0, 0x8000_0000u32.swap_bytes(), ram);
    }

    /// Write `data` at `lba` by PIO (one sector a block, or WRITE MULTIPLE
    /// with 8), or DMA; 28- or 48-bit.
    fn write(c: &mut AtaCell, ram: &mut [u8], rng: &mut Rng, lba: u64, data: &[u8], how: u64) {
        let n = data.len() / SECTOR;
        let ext = n > 256 || lba + n as u64 > 1 << 28 || how & 4 != 0;
        match how & 3 {
            0 | 1 => {
                let command = match (how & 3, ext) {
                    (0, false) => 0x30,
                    (0, true) => 0x34,
                    (_, false) => 0xC5,
                    (_, true) => 0x39,
                };
                task_file(c, ram, lba, n, ext, command);
                for w in data.chunks(2) {
                    c.write(0, u32::from(w[0]) << 8 | u32::from(w[1]), 2, ram);
                }
                let status = finish(c, ram);
                assert_eq!(status & 0x89, 0, "PIO write status {status:02X}");
            }
            _ => {
                ram[BUFFER..BUFFER + data.len()].copy_from_slice(data);
                start_dma(c, ram, rng, data.len(), false);
                task_file(c, ram, lba, n, ext, if ext { 0x35 } else { 0xCA });
                let status = finish(c, ram);
                assert_eq!(status & 0x89, 0, "DMA write status {status:02X}");
                stop_dma(c, ram);
            }
        }
    }

    /// Read `n` sectors at `lba` by PIO or DMA.
    fn read(
        c: &mut AtaCell,
        ram: &mut [u8],
        rng: &mut Rng,
        lba: u64,
        n: usize,
        dma: bool,
    ) -> Vec<u8> {
        let ext = n > 256 || lba + n as u64 > 1 << 28;
        if dma {
            ram[BUFFER..BUFFER + n * SECTOR].fill(0xEE);
            start_dma(c, ram, rng, n * SECTOR, true);
            task_file(c, ram, lba, n, ext, if ext { 0x25 } else { 0xC8 });
            let status = finish(c, ram);
            assert_eq!(status & 0x89, 0, "DMA read status {status:02X}");
            stop_dma(c, ram);
            ram[BUFFER..BUFFER + n * SECTOR].to_vec()
        } else {
            task_file(c, ram, lba, n, ext, if ext { 0x24 } else { 0x20 });
            let status = finish(c, ram);
            assert_eq!(status & 0x89, 0x08, "PIO read status {status:02X}");
            let mut out = Vec::with_capacity(n * SECTOR);
            for _ in 0..n * SECTOR / 2 {
                let w = c.read(0, 2, ram);
                out.extend([(w >> 8) as u8, w as u8]);
            }
            out
        }
    }

    /// Random writes of every kind, each read back by PIO or DMA, against a
    /// copy kept here. `starts` are the places the writes cluster around
    /// (so that they overlap, cross 1 MB chunks of a sparse image and the
    /// 28-bit limit).
    fn round_trips(
        c: &mut AtaCell,
        sectors: u64,
        starts: &[u64],
        seed: u64,
    ) -> BTreeMap<u64, Vec<u8>> {
        let mut ram = vec![0u8; BUFFER + 70_000 * SECTOR];
        let mut rng = Rng(seed);
        let mut copy: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
        c.ata.verify_writes = true;
        // SET MULTIPLE MODE 8, for WRITE MULTIPLE.
        set(c, &mut ram, 6, 0xE0);
        set(c, &mut ram, 2, 8);
        set(c, &mut ram, 7, 0xC6);
        finish(c, &mut ram);
        for op in 0..300 {
            let how = rng.below(8);
            // Whole multiples of 8 for WRITE MULTIPLE; up to 256 (count 0)
            // in 28 bits, beyond that in 48.
            let mut n = 1 + rng.below(if how & 3 == 1 { 32 } else { 300 }) as usize;
            if how & 3 == 1 {
                n *= 8;
            }
            let base = starts[rng.below(starts.len() as u64) as usize];
            let lba = (base + rng.below(6000)).min(sectors - n as u64);
            let data: Vec<u8> = (0..n * SECTOR)
                .map(|_| {
                    // Zeros now and then: a zero sector into an unwritten
                    // chunk of a sparse image is not stored.
                    if op % 5 == 0 {
                        0
                    } else {
                        rng.next() as u8
                    }
                })
                .collect();
            write(c, &mut ram, &mut rng, lba, &data, how);
            for (k, s) in data.chunks(SECTOR).enumerate() {
                copy.insert(lba + k as u64, s.to_vec());
            }
            // Read back a span around it.
            let from = lba.saturating_sub(rng.below(8));
            let m = ((lba + n as u64 + rng.below(8)).min(sectors) - from) as usize;
            let dma = rng.next() & 1 == 0;
            let back = read(c, &mut ram, &mut rng, from, m, dma);
            for (k, s) in back.chunks(SECTOR).enumerate() {
                let want = copy
                    .get(&(from + k as u64))
                    .cloned()
                    .unwrap_or(vec![0; SECTOR]);
                assert!(
                    s == want.as_slice(),
                    "op {op} (how {how}): sector {} read back wrong",
                    from + k as u64
                );
            }
        }
        assert_eq!(c.ata.write_mismatches, 0);
        assert!(c.ata.errors.is_empty(), "{:?}", c.ata.errors);
        copy
    }

    /// Descriptors at `at`, each (command, bytes, address, interrupt
    /// always), then a STOP; where the STOP is.
    fn program(ram: &mut [u8], mut at: usize, pieces: &[(u16, usize, usize, bool)]) -> usize {
        for &(op, len, addr, irq) in pieces {
            let d = &mut ram[at..at + 16];
            d.fill(0);
            d[0..2].copy_from_slice(&(len as u16).to_le_bytes());
            let command = op << 12 | if irq { 3 << 4 } else { 0 };
            d[2..4].copy_from_slice(&command.to_le_bytes());
            d[4..8].copy_from_slice(&(addr as u32).to_le_bytes());
            at += 16;
        }
        ram[at..at + 16].fill(0);
        ram[at + 2..at + 4].copy_from_slice(&(cmd::STOP << 12).to_le_bytes());
        at
    }

    /// The channel's control register, as the driver writes it (mask in
    /// the high half).
    fn control(c: &mut AtaCell, ram: &mut [u8], mask: u32, value: u32) {
        c.dma_write(0, (mask << 16 | value).swap_bytes(), ram);
    }

    fn let_it_run(c: &mut AtaCell, ram: &mut [u8]) {
        for _ in 0..50 {
            c.advance(100, ram);
        }
    }

    /// Mac OS X's ATA driver gives the DBDMA channel a list of limited
    /// length; a transfer that needs more ends the list with an interrupt
    /// and a STOP and, when that interrupt comes, carries on with another
    /// list. One WRITE DMA of 40 sectors whose first program stops after
    /// 7.5 of them (in two pieces, the second interrupting), continued in
    /// the three ways a driver can: the STOP overwritten in place and
    /// WAKE; a new command pointer and WAKE, RUN still set; RUN cleared, a
    /// new command pointer and RUN. The drive waits between the programs,
    /// the disk is written once, whole, at the end: one entry in the write
    /// log, verified, and the data reads back.
    #[test]
    fn one_dma_write_split_across_dbdma_programs_lands_once_and_whole() {
        for how in 0..3 {
            let sectors = 1024;
            let mut c = AtaCell::new();
            c.attach(0, Drive::disk(vec![0; sectors * SECTOR]));
            c.ata.verify_writes = true;
            let mut ram = vec![0u8; BUFFER + 64 * SECTOR];
            let mut rng = Rng(5 + how);
            let n = 40;
            let data: Vec<u8> = (0..n * SECTOR).map(|_| rng.next() as u8).collect();
            ram[BUFFER..BUFFER + data.len()].copy_from_slice(&data);
            let first = 7 * SECTOR + SECTOR / 2;
            let stop = program(
                &mut ram,
                PROGRAM,
                &[
                    (cmd::OUTPUT_MORE, 1000, BUFFER, false),
                    (cmd::OUTPUT_MORE, first - 1000, BUFFER + 1000, true),
                ],
            );
            c.dma_write(0x0C, (PROGRAM as u32).swap_bytes(), &mut ram);
            control(&mut c, &mut ram, 0x8000, 0x8000);
            task_file(&mut c, &mut ram, 100, n, false, 0xCA);
            let_it_run(&mut c, &mut ram);
            // The first list is done: its interrupt, the channel idle with
            // RUN set, the drive still waiting for the rest.
            assert!(c.dma_edges > 0, "how {how}: the list's interrupt");
            let status = c.dma_read(4).swap_bytes();
            assert_eq!(status & 0x8400, 0x8000, "how {how}: stopped, RUN set");
            assert!(!c.lines().0, "how {how}: the drive has not finished");
            assert_eq!(c.ata.write_log.len(), 0);
            let image = c.drive(0).unwrap().image.as_ref().unwrap();
            assert!(
                image.iter().all(|&b| b == 0),
                "how {how}: nothing written yet"
            );
            // The rest, from where the first list left off.
            let rest = [(cmd::OUTPUT_LAST, n * SECTOR - first, BUFFER + first, true)];
            match how {
                0 => {
                    program(&mut ram, stop, &rest);
                    control(&mut c, &mut ram, 0x1000, 0x1000);
                }
                1 => {
                    program(&mut ram, PROGRAM + 0x400, &rest);
                    c.dma_write(0x0C, (PROGRAM as u32 + 0x400).swap_bytes(), &mut ram);
                    control(&mut c, &mut ram, 0x1000, 0x1000);
                }
                _ => {
                    program(&mut ram, PROGRAM + 0x400, &rest);
                    control(&mut c, &mut ram, 0x8000, 0);
                    c.dma_write(0x0C, (PROGRAM as u32 + 0x400).swap_bytes(), &mut ram);
                    control(&mut c, &mut ram, 0x8000, 0x8000);
                }
            }
            let status = finish(&mut c, &mut ram);
            assert_eq!(status & 0x89, 0, "how {how}: status {status:02X}");
            stop_dma(&mut c, &mut ram);
            assert_eq!(
                c.ata.write_log.iter().copied().collect::<Vec<_>>(),
                [(0, 100, 40)]
            );
            assert_eq!(c.ata.write_mismatches, 0);
            let back = read(&mut c, &mut ram, &mut rng, 100, n, true);
            assert!(back == data, "how {how}: read back different");
            let image = c.drive(0).unwrap().image.as_ref().unwrap();
            assert_eq!(&image[100 * SECTOR..140 * SECTOR], data.as_slice());
            assert!(image[..100 * SECTOR].iter().all(|&b| b == 0));
            assert!(image[140 * SECTOR..].iter().all(|&b| b == 0));
        }
    }

    /// The channel's interrupt comes before the drive's: for a read whose
    /// program is full (eight pieces, as the Mac OS's ATA driver makes them)
    /// the channel interrupts when the last byte is in RAM, the driver's
    /// follow-up program (empty) runs while the drive is still busy, and
    /// only then does the drive say it is done. On the Beige G3, Mac OS
    /// 8.5's driver failed the read otherwise. A channel started while the
    /// drive works on its command moves nothing before it is ready.
    #[test]
    fn the_channel_interrupts_before_the_drive_says_it_is_done() {
        let mut c = AtaCell::new();
        let image: Vec<u8> = (0..64 * SECTOR).map(|i| (i / 7) as u8).collect();
        c.attach(0, Drive::disk(image.clone()));
        let mut ram = vec![0u8; BUFFER + 64 * SECTOR];
        let mut pieces: Vec<_> = (0..8)
            .map(|k| (cmd::INPUT_MORE, 2 * SECTOR, BUFFER + 2 * SECTOR * k, false))
            .collect();
        pieces.push((cmd::NOP, 0, 0, true));
        program(&mut ram, PROGRAM, &pieces);
        task_file(&mut c, &mut ram, 8, 16, false, 0xC8);
        c.dma_write(0x0C, (PROGRAM as u32).swap_bytes(), &mut ram);
        control(&mut c, &mut ram, 0x8000, 0x8000);
        assert!(ram[BUFFER..].iter().all(|&b| b == 0), "the drive is busy");
        assert_eq!((c.lines(), c.dma_edges), ((false, false), 0));
        c.advance(ATA_COMMAND_CYCLES, &mut ram);
        assert!(ram[BUFFER..BUFFER + 16 * SECTOR] == image[8 * SECTOR..24 * SECTOR]);
        assert_eq!(c.lines(), (false, true), "the channel's interrupt alone");
        assert_eq!(std::mem::take(&mut c.dma_edges), 1);
        // The follow-up program: one more interrupt, still before the drive's.
        program(&mut ram, PROGRAM, &[(cmd::NOP, 0, 0, true)]);
        c.advance(200, &mut ram);
        c.dma_write(0x0C, (PROGRAM as u32).swap_bytes(), &mut ram);
        control(&mut c, &mut ram, 0x9000, 0x9000);
        assert_eq!(std::mem::take(&mut c.dma_edges), 1, "at once");
        c.advance(ATA_STATUS_CYCLES - 201, &mut ram);
        assert!(!c.lines().0, "the drive takes its time");
        c.advance(1, &mut ram);
        assert!(c.lines().0, "and is done");
        assert_eq!(c.read(0x70, 1, &mut ram) & 0x89, 0);
        assert_eq!((c.lines().0, c.dma_edges), (false, 0));
    }

    /// A DMA write cut off part-way by the driver's software reset (SRST in
    /// the device control register) or by a reset of the whole cell, on a
    /// sparse image: the drive takes a write whole or not at all, so
    /// nothing of it reaches the disk (no torn sectors); the drive answers
    /// the next command, whose write lands, is verified and is in the file
    /// when it is opened again.
    #[test]
    fn a_dma_write_cut_off_by_a_reset_leaves_the_disk_as_it_was() {
        for hard in [false, true] {
            let path = std::env::temp_dir().join(format!(
                "ppc-g4-ata-reset-{}-{hard}.hda",
                std::process::id()
            ));
            let image = mac_core::sparse::SparseImage::create(&path, 4096 * SECTOR as u64).unwrap();
            let mut c = AtaCell::new();
            c.attach(0, Drive::sparse_disk(image));
            c.ata.verify_writes = true;
            let mut ram = vec![0u8; BUFFER + 64 * SECTOR];
            let mut rng = Rng(9);
            // What is there before: one write, whole.
            let old: Vec<u8> = (0..16 * SECTOR).map(|_| rng.next() as u8).collect();
            write(&mut c, &mut ram, &mut rng, 200, &old, 2);
            // A 16-sector write over it that stops after 5.5 sectors.
            let new: Vec<u8> = (0..16 * SECTOR).map(|_| rng.next() as u8).collect();
            ram[BUFFER..BUFFER + new.len()].copy_from_slice(&new);
            program(
                &mut ram,
                PROGRAM,
                &[(cmd::OUTPUT_MORE, 5 * SECTOR + 256, BUFFER, true)],
            );
            c.dma_write(0x0C, (PROGRAM as u32).swap_bytes(), &mut ram);
            control(&mut c, &mut ram, 0x8000, 0x8000);
            task_file(&mut c, &mut ram, 200, 16, false, 0xCA);
            let_it_run(&mut c, &mut ram);
            assert!(!c.lines().0, "the drive waits for the rest");
            stop_dma(&mut c, &mut ram);
            if hard {
                // The machine's reset: the drives move to a cell in its
                // power-on state, as `Sawtooth::reset` does.
                let mut fresh = AtaCell::new();
                fresh.ata.verify_writes = true;
                let mut d = c.ata.drives[0].take().unwrap();
                d.power_on();
                fresh.attach(0, d);
                c = fresh;
            } else {
                set(&mut c, &mut ram, 0x16, 0x04);
                set(&mut c, &mut ram, 0x16, 0x00);
                let_it_run(&mut c, &mut ram);
                assert_eq!(c.read(0x70, 1, &mut ram) & 0x80, 0, "SRST released");
            }
            let back = read(&mut c, &mut ram, &mut rng, 200, 16, false);
            assert!(
                back == old,
                "hard {hard}: the cut-off write reached the disk"
            );
            // The next write is whole and stays in the file.
            write(&mut c, &mut ram, &mut rng, 200, &new, 2);
            assert_eq!(c.ata.write_mismatches, 0);
            assert_eq!(c.ata.write_log.back(), Some(&(0, 200, 16)));
            drop(c);
            let again = mac_core::sparse::SparseImage::open(&path).unwrap();
            let mut s = vec![0u8; 16 * SECTOR];
            again.read_at(200 * SECTOR as u64, &mut s).unwrap();
            assert!(s == new, "hard {hard}: the file holds the last write");
            drop(again);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn writes_of_every_kind_read_back_from_a_disk_in_memory() {
        let sectors = 64 * 1024;
        let mut c = AtaCell::new();
        c.attach(0, Drive::disk(vec![0; sectors * SECTOR]));
        let copy = round_trips(
            &mut c,
            sectors as u64,
            &[0, 2040, 30_000, sectors as u64 - 300],
            7,
        );
        let image = c.drive(0).unwrap().image.as_ref().unwrap();
        for (lba, s) in copy {
            let at = lba as usize * SECTOR;
            assert_eq!(&image[at..at + SECTOR], s.as_slice(), "sector {lba}");
        }
    }

    #[test]
    fn writes_of_every_kind_read_back_from_a_sparse_image_and_stay_in_the_file() {
        let path =
            std::env::temp_dir().join(format!("ppc-g4-ata-round-trips-{}.hda", std::process::id()));
        // 16 GB: past the 28-bit limit, so that 48-bit commands reach it.
        let sectors: u64 = 32 << 20;
        let image = mac_core::sparse::SparseImage::create(&path, sectors * SECTOR as u64).unwrap();
        let mut c = AtaCell::new();
        c.attach(0, Drive::sparse_disk(image));
        let copy = round_trips(
            &mut c,
            sectors,
            &[0, 2040, (1 << 28) - 3000, (1 << 24) - 100, sectors - 300],
            11,
        );
        // What was written is in the file, read through another handle
        // opened afresh.
        drop(c);
        let again = mac_core::sparse::SparseImage::open(&path).unwrap();
        let mut s = vec![0u8; SECTOR];
        for (lba, want) in copy {
            again.read_at(lba * SECTOR as u64, &mut s).unwrap();
            assert_eq!(s, want, "sector {lba} in the file");
        }
        drop(again);
        let _ = std::fs::remove_file(&path);
    }
}
