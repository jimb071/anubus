//! The SWIM (Sander-Wozniak Integrated Machine), Apple's floppy controller
//! of the SE FDHD, the Macintosh II family's later boards and the Classic:
//! an IWM for 400K/800K GCR disks and the ISM (Integrated Sander Machine)
//! for 720K/1.44 MB MFM disks, behind the same sixteen addresses.
//!
//! It starts as an IWM. Four writes to the IWM's mode register with bit 6
//! set, clear, set, set (`$57 $17 $57 $57`) switch it to the ISM; clearing
//! bit 6 of the ISM's mode register (through its "zeroes" register)
//! switches it back.
//!
//! **IWM.** Each address (`reg` 0 to 15, from address bits 9-12 on the
//! compact Macs) flips one of eight lines: the phases CA0, CA1, CA2 and
//! LSTRB, the drive enable (the "motor" line), the drive select, Q6 and
//! Q7. Q6 and Q7 pick what a read returns: the data register (nibbles off
//! the disk, bit 7 set when one is complete, cleared once read), the
//! status register (the drive's sense line, the enable, the mode), or the
//! write handshake (ready, no underrun). With both set, writing the data
//! register writes to the disk (the drive enabled) or the mode register
//! (not enabled).
//!
//! **ISM.** Writes go to registers 0-7 and reads come from 8-15: data
//! (0/8), mark (1/9), CRC (2, write) and error (10, read), the 16 timing
//! parameters (3/11), the phases (4/12), setup (5/13), the mode register
//! (6 clears bits, 7 sets them; 14 reads it) and the handshake (15). The
//! mode bits are: 0 clear the FIFO, 1 enable drive 1, 2 enable drive 2,
//! 3 action (run the read or write), 4 write, 5 head select, 6 ISM, 7
//! motor (the enable line). Data pass through a two-byte FIFO; each entry
//! carries whether it is a mark and whether the CRC so far is non-zero,
//! which the handshake reports for the byte at its head (bit 0 mark, bit 1
//! CRC error, bit 3 sense, bit 4 motor, bit 5 an error, bit 6 two bytes
//! ready or free, bit 7 one). A read waits for the start of a field (a
//! run of marks) before it fills the FIFO, so the first byte read is its
//! first mark.
//!
//! **Drives.** Two: drive 1 is enabled by the IWM's select line clear or
//! ISM mode bit 1, drive 2 by the select line set or mode bit 2, each only
//! while the enable ("motor") line is on. On the SE FDHD drive 1's cable
//! also goes through VIA PA4, which picks the upper (PA4 set, the one
//! fitted) or lower internal drive; drive 2 is the external drive. The
//! machine supplies PA4 and the head-select line SEL (VIA PA5) with
//! [`Swim::set_via_lines`].
//!
//! **Time** is the machine's CPU cycle count, passed to every access. A
//! disk turns under the head in real time: a nibble every 16 us in GCR, a
//! byte every 16 us (1.44 MB) or 32 us (720K) in MFM. A program that reads
//! too slowly loses bytes (an overrun), one that writes too slowly runs
//! the controller dry (an underrun), as on the hardware.
//!
//! Nothing here depends on a ROM: any machine with a SWIM wires its
//! sixteen addresses, its clock and its two VIA lines to it.

use crate::floppy::{self, gcr, mfm, DiskFormat, FloppyDrive, Track};

/// IWM lines (bit n is line n): CA0 CA1 CA2 LSTRB, ENABLE, SELECT, Q6, Q7.
const L_LSTRB: u8 = 0x08;
const L_ENABLE: u8 = 0x10;
const L_SELECT: u8 = 0x20;
const L_Q6: u8 = 0x40;
const L_Q7: u8 = 0x80;

/// ISM mode register bits.
pub const MODE_CLEAR_FIFO: u8 = 0x01;
pub const MODE_DRIVE1: u8 = 0x02;
pub const MODE_DRIVE2: u8 = 0x04;
pub const MODE_ACTION: u8 = 0x08;
pub const MODE_WRITE: u8 = 0x10;
pub const MODE_HEAD: u8 = 0x20;
pub const MODE_ISM: u8 = 0x40;
pub const MODE_MOTOR: u8 = 0x80;

/// ISM error register bits.
pub const ERR_UNDERRUN: u8 = 0x01;
pub const ERR_MARK_AS_DATA: u8 = 0x02;
pub const ERR_OVERRUN: u8 = 0x04;

/// One FIFO entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Entry {
    byte: u8,
    mark: bool,
    /// Reading: the CRC through this byte is not zero. Writing: this entry
    /// is the CRC (two bytes on the disk).
    crc: bool,
}

/// The ISM's data path while the action bit is set.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct IsmRun {
    /// Time (ns) the next byte is done under the head.
    next_ns: u64,
    /// Index in the track of that byte.
    pos: usize,
    /// Reading: a field start was found and bytes flow.
    synced: bool,
    crc: u16,
    last_mark: bool,
    /// The drive (0 or 1), and the track and side the run is on.
    drive: usize,
    track: u8,
    side: u8,
    /// Writing: what went to the disk, and the sector under the head first.
    written: Vec<(u8, bool)>,
    current: Option<u8>,
    wcrc: u16,
    wlast_mark: bool,
}

/// The IWM's write: what the program handed it and its timing.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct IwmWrite {
    /// Time the shifter takes the next byte from the buffer.
    next_ns: u64,
    full: bool,
    underrun: bool,
    drive: usize,
    track: u8,
    side: u8,
    /// The disk position (in nibbles) the first byte went down at.
    start_nibble: u64,
    written: Vec<(u8, bool)>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Swim {
    /// The two drives: drive 1 (internal) and drive 2 (external).
    pub drives: [FloppyDrive; 2],
    /// The CPU clock the access times count.
    clock_hz: u64,
    /// VIA PA5: head select, also a register address line.
    sel: bool,
    /// VIA PA4 on the SE: drive 1's cable picks the upper internal drive.
    pa4: bool,
    /// The board routes drive 1 through PA4 (the SE and SE FDHD).
    pub pa4_selects_internal: bool,
    // IWM
    lines: u8,
    iwm_mode: u8,
    /// Bit 6 of the last four mode writes, newest in bit 0: `1011`
    /// switches to the ISM.
    magic: u8,
    /// Absolute index of the last nibble read from the data register.
    last_nibble: u64,
    /// Each drive's GCR track turned by this many nibbles: where a format
    /// put the address fields it wrote (see `iwm_end_write`).
    #[serde(default)]
    rotation: [u64; 2],
    iwm_write: Option<IwmWrite>,
    // ISM
    ism: bool,
    mode: u8,
    setup: u8,
    phases: u8,
    params: [u8; 16],
    param_index: usize,
    error: u8,
    /// The IWM configuration register (the CRC address, written outside a write).
    iwm_config: u8,
    fifo: Vec<Entry>,
    run: Option<IsmRun>,
    /// Phase 3 (LSTRB) as the drive last saw it.
    lstrb: bool,
    /// Blocks read and written by each drive: `[drive][read, write]`.
    pub blocks: [[u64; 2]; 2],
    #[serde(skip)]
    cache: [Option<Track>; 2],
}

impl Default for Swim {
    fn default() -> Self {
        Swim::new(7_833_600)
    }
}

/// The disk images in the two drives, for one access.
pub type Disks<'a> = [Option<&'a mut Vec<u8>>; 2];

impl Swim {
    /// A SWIM clocked with the CPU at `clock_hz`, in IWM mode, with no
    /// drives connected.
    pub fn new(clock_hz: u32) -> Self {
        Swim {
            drives: [FloppyDrive::default(), FloppyDrive::default()],
            clock_hz: u64::from(clock_hz),
            sel: false,
            pa4: true,
            pa4_selects_internal: false,
            lines: 0,
            iwm_mode: 0,
            magic: 0,
            last_nibble: 0,
            rotation: [0; 2],
            iwm_write: None,
            ism: false,
            mode: 0,
            setup: 0,
            phases: 0,
            params: [0; 16],
            param_index: 0,
            error: 0,
            iwm_config: 0,
            fifo: Vec::new(),
            run: None,
            lstrb: false,
            blocks: [[0; 2]; 2],
            cache: [None, None],
        }
    }

    /// The chip is in ISM mode.
    pub fn is_ism(&self) -> bool {
        self.ism
    }

    /// The IWM mode register.
    pub fn iwm_mode(&self) -> u8 {
        self.iwm_mode
    }

    /// The ISM mode register.
    pub fn ism_mode(&self) -> u8 {
        self.mode
    }

    /// The VIA lines the board wires to the drives: SEL (PA5) and PA4.
    pub fn set_via_lines(&mut self, sel: bool, pa4: bool) {
        self.sel = sel;
        self.pa4 = pa4;
    }

    /// Put a disk of `len` bytes in drive `slot` (0 internal, 1 external).
    pub fn insert_disk(&mut self, slot: usize, len: usize, write_protected: bool) {
        self.drives[slot].insert(DiskFormat::from_len(len), write_protected);
        self.cache[slot] = None;
    }

    /// Take the disk out of drive `slot` by hand.
    pub fn remove_disk(&mut self, slot: usize) {
        self.drives[slot].remove();
        self.drives[slot].ejected = false;
        self.cache[slot] = None;
    }

    /// The drive that pushed its disk out (by the eject command) since the
    /// last call: the machine takes its image away.
    pub fn take_eject(&mut self) -> Option<usize> {
        let slot = self.drives.iter().position(|d| d.ejected)?;
        self.drives[slot].ejected = false;
        Some(slot)
    }

    fn ns(&self, now: u64) -> u64 {
        (u128::from(now) * 1_000_000_000 / u128::from(self.clock_hz.max(1))) as u64
    }

    /// The enable line is on.
    fn enabled(&self) -> bool {
        if self.ism {
            self.mode & MODE_MOTOR != 0
        } else {
            self.lines & L_ENABLE != 0
        }
    }

    /// The drive the enable lines reach, if one is enabled and fitted.
    fn selected(&self) -> Option<usize> {
        if !self.enabled() {
            return None;
        }
        let second = if self.ism {
            match (self.mode & MODE_DRIVE1 != 0, self.mode & MODE_DRIVE2 != 0) {
                (true, _) => false,
                (false, true) => true,
                (false, false) => return None,
            }
        } else {
            self.lines & L_SELECT != 0
        };
        if second {
            Some(1)
        } else if self.pa4_selects_internal && !self.pa4 {
            None // the lower internal drive: not fitted
        } else {
            Some(0)
        }
    }

    /// The phase lines CA0-CA2 and LSTRB as the drives see them.
    fn phase_lines(&self) -> u8 {
        if self.ism {
            self.phases & (self.phases >> 4) & 0x0F
        } else {
            self.lines & 0x0F
        }
    }

    /// The drive register the lines address: `CA2 CA1 CA0 SEL`.
    fn drive_reg(&self) -> u8 {
        let p = self.phase_lines();
        ((p & 4) << 1) | ((p & 2) << 1) | ((p & 1) << 1) | u8::from(self.sel)
    }

    /// The sense line from the selected drive (high when none is).
    fn sense(&self, now_ns: u64) -> bool {
        match self.selected() {
            Some(d) => self.drives[d].sense(self.drive_reg(), now_ns),
            None => true,
        }
    }

    /// LSTRB rising: the selected drive takes the command on its lines.
    fn update_strobe(&mut self) {
        let strobe = self.phase_lines() & L_LSTRB != 0;
        if strobe && !self.lstrb {
            if let Some(d) = self.selected() {
                let p = self.phase_lines();
                let addr = ((p & 2) << 1) | ((p & 1) << 1) | u8::from(self.sel);
                self.drives[d].command(addr, p & 4 != 0);
                if self.drives[d].disk.is_none() {
                    self.cache[d] = None;
                }
            }
        }
        self.lstrb = strobe;
    }

    /// The selected drive's current track laid out, if its disk turns.
    fn track(&mut self, d: usize, disks: &Disks) -> Option<&Track> {
        let drive = &self.drives[d];
        let disk = drive.disk?;
        if !drive.spinning() {
            return None;
        }
        let image = disks[d].as_deref()?;
        let side = u8::from(self.sel).min(disk.format.sides() - 1);
        let key = (drive.media_gen, drive.track, side);
        if self.cache[d].as_ref().map(|t| t.key) != Some(key) {
            let mut t = Track::build(disk.format, image, drive.track, side);
            t.key = key;
            self.cache[d] = Some(t);
        }
        self.cache[d].as_ref()
    }

    // ---- access ----------------------------------------------------------

    /// A read of register `reg` (0-15) at CPU cycle `now`.
    pub fn read(&mut self, reg: u8, now: u64, disks: &mut Disks) -> u8 {
        let reg = reg & 0xF;
        if self.ism {
            return self.ism_read(reg, now, disks);
        }
        self.iwm_touch(reg, disks);
        self.iwm_read(now, disks)
    }

    /// A write of `val` to register `reg` (0-15) at CPU cycle `now`.
    pub fn write(&mut self, reg: u8, val: u8, now: u64, disks: &mut Disks) {
        let reg = reg & 0xF;
        if self.ism {
            return self.ism_write(reg, val, now, disks);
        }
        self.iwm_touch(reg, disks);
        if self.lines & (L_Q6 | L_Q7) == L_Q6 | L_Q7 {
            if self.lines & L_ENABLE != 0 {
                self.iwm_data_write(val, now);
            } else {
                self.iwm_mode_write(val);
            }
        }
    }

    /// Bring the controller's data path up to `now` (the machine calls
    /// this now and then so a run left going does not fall behind).
    pub fn sync(&mut self, now: u64, disks: &mut Disks) {
        if self.ism {
            self.ism_advance(now, disks);
        }
    }

    // ---- IWM -------------------------------------------------------------

    fn iwm_touch(&mut self, reg: u8, disks: &mut Disks) {
        let line = 1u8 << (reg >> 1);
        let before = self.lines;
        if reg & 1 != 0 {
            self.lines |= line;
        } else {
            self.lines &= !line;
        }
        // Leaving write mode (Q7 off, or the drive disabled) ends a write.
        let writing = |l: u8| l & L_Q7 != 0 && l & L_ENABLE != 0;
        if writing(before) && !writing(self.lines) {
            self.iwm_end_write(disks);
        }
        self.update_strobe();
    }

    fn iwm_mode_write(&mut self, val: u8) {
        self.magic = ((self.magic << 1) | u8::from(val & 0x40 != 0)) & 0xF;
        self.iwm_mode = val & 0x1F;
        if self.magic == 0b1011 {
            self.magic = 0;
            self.enter_ism();
        }
    }

    fn enter_ism(&mut self) {
        self.ism = true;
        self.mode = MODE_ISM;
        self.fifo.clear();
        self.run = None;
        self.param_index = 0;
        self.error = 0;
    }

    fn iwm_read(&mut self, now: u64, disks: &mut Disks) -> u8 {
        let now_ns = self.ns(now);
        match (self.lines & L_Q6 != 0, self.lines & L_Q7 != 0) {
            // Status: sense, enable, mode.
            (true, false) => {
                u8::from(self.sense(now_ns)) << 7
                    | u8::from(self.lines & L_ENABLE != 0) << 5
                    | (self.iwm_mode & 0x1F)
            }
            // Write handshake: bit 7 ready for a byte, bit 6 no underrun.
            (false, true) => {
                let (ready, ok) = match self.iwm_write.as_mut() {
                    Some(w) => {
                        w.advance(now_ns);
                        (!w.full, !w.underrun)
                    }
                    None => (true, true),
                };
                u8::from(ready) << 7 | u8::from(ok) << 6 | 0x3F
            }
            (true, true) => 0xFF,
            // Data: the nibble just completed under the head, once.
            (false, false) => {
                let Some(d) = self.selected() else {
                    return 0xFF;
                };
                let (cell, len) = match self.track(d, disks) {
                    Some(t) if !t.mfm => (t.cell_ns, t.bytes.len() as u64),
                    _ => return 0,
                };
                // Nibble k is under the head from k * cell to (k + 1) * cell:
                // the one last completed is n - 1, handed out once. (A
                // clock that went back, from a restored state, starts over.)
                let n = now_ns / cell;
                if n == 0 {
                    return 0;
                }
                let latest = n - 1;
                if latest <= self.last_nibble && self.last_nibble - latest < len {
                    return 0;
                }
                self.last_nibble = latest;
                let idx = ((latest + self.rotation[d]) % len) as usize;
                let Some(t) = self.cache[d].as_ref() else {
                    return 0;
                };
                let v = t.bytes[idx];
                if t.data_starts.binary_search(&idx).is_ok() {
                    self.blocks[d][0] += 1;
                }
                v
            }
        }
    }

    /// A byte for the disk: the first goes straight to the shifter, the
    /// rest wait in the buffer for it.
    fn iwm_data_write(&mut self, val: u8, now: u64) {
        let now_ns = self.ns(now);
        match self.iwm_write.as_mut() {
            Some(w) => {
                w.advance(now_ns);
                w.full = true;
                w.written.push((val, false));
            }
            None => {
                let d = self.selected().unwrap_or(0);
                self.iwm_write = Some(IwmWrite {
                    next_ns: now_ns + floppy::GCR_NIBBLE_NS,
                    start_nibble: now_ns / floppy::GCR_NIBBLE_NS + 1,
                    drive: d,
                    track: self.drives[d].track,
                    side: u8::from(self.sel),
                    written: vec![(val, false)],
                    ..Default::default()
                });
            }
        }
    }

    fn iwm_end_write(&mut self, disks: &mut Disks) {
        if let Some(w) = self.iwm_write.take() {
            self.store(w.drive, w.track, w.side, &w.written, None, disks);
            self.align_to_format(&w, disks);
        }
    }

    /// After a write that laid down address fields (a format), turn the
    /// drive's track so the first of them is where it went down on the
    /// disk. The driver checks this: a format writes a long run of syncs,
    /// then the sectors, a little more than one turn in all, so its tail
    /// overwrites the syncs and the first address field read after it is
    /// sector 0's (System 6's patch to the SE FDHD's format returns
    /// seekErr, -81, when it is another), and the syncs left between the
    /// tail and that field set the gap it uses on the next try.
    fn align_to_format(&mut self, w: &IwmWrite, disks: &Disks) {
        let Some(at) = w
            .written
            .windows(5)
            .position(|f| f[0].0 == 0xD5 && f[1].0 == 0xAA && f[2].0 == 0x96)
        else {
            return;
        };
        let Some(sector) = gcr::value_of(w.written[at + 4].0) else {
            return;
        };
        let (Some(disk), Some(image)) = (self.drives[w.drive].disk, disks[w.drive].as_deref())
        else {
            return;
        };
        let t = Track::build(disk.format, image, w.track, w.side);
        let Some(&(pos, _)) = t.ids.iter().find(|&&(_, s)| s == sector) else {
            return;
        };
        let len = t.bytes.len() as u64;
        let written_at = (w.start_nibble + at as u64) % len;
        self.rotation[w.drive] = (pos as u64 + len - written_at) % len;
    }

    /// Store a finished write into drive `d`'s image.
    fn store(
        &mut self,
        d: usize,
        track: u8,
        side: u8,
        written: &[(u8, bool)],
        current: Option<u8>,
        disks: &mut Disks,
    ) {
        let Some(disk) = self.drives[d].disk else {
            return;
        };
        if disk.write_protected {
            return;
        }
        let Some(image) = disks[d].as_deref_mut() else {
            return;
        };
        let n = floppy::store_written(disk.format, image, track, side, written, current);
        if n > 0 {
            self.blocks[d][1] += u64::from(n);
            self.cache[d] = None;
        }
    }

    // ---- ISM -------------------------------------------------------------

    fn ism_read(&mut self, reg: u8, now: u64, disks: &mut Disks) -> u8 {
        self.ism_advance(now, disks);
        let now_ns = self.ns(now);
        match reg {
            // Data and mark: the byte at the head of the FIFO.
            8 | 9 => {
                if self.mode & MODE_WRITE != 0 || self.fifo.is_empty() {
                    return 0xFF;
                }
                let e = self.fifo.remove(0);
                if reg == 8 && e.mark {
                    self.error |= ERR_MARK_AS_DATA;
                }
                e.byte
            }
            10 => std::mem::take(&mut self.error),
            11 => {
                let v = self.params[self.param_index];
                self.param_index = (self.param_index + 1) % 16;
                v
            }
            12 => self.phases,
            13 => self.setup,
            14 => self.mode,
            15 => {
                let head = self.fifo.first().copied();
                let writing = self.mode & MODE_WRITE != 0;
                let (one, two) = if writing {
                    (self.fifo.len() < 2, self.fifo.is_empty())
                } else {
                    (!self.fifo.is_empty(), self.fifo.len() >= 2)
                };
                let reading = !writing && head.is_some();
                u8::from(reading && head.is_some_and(|e| e.mark))
                    | u8::from(reading && head.is_some_and(|e| e.crc)) << 1
                    | u8::from(self.sense(now_ns)) << 3
                    | u8::from(self.mode & MODE_MOTOR != 0) << 4
                    | u8::from(self.error != 0) << 5
                    | u8::from(two) << 6
                    | u8::from(one) << 7
            }
            // Reads of the write registers.
            _ => 0xFF,
        }
    }

    fn ism_write(&mut self, reg: u8, val: u8, now: u64, disks: &mut Disks) {
        self.ism_advance(now, disks);
        match reg {
            0 | 1 => self.fifo_put(Entry {
                byte: val,
                mark: reg == 1,
                crc: false,
            }),
            2 => {
                if self.mode & MODE_WRITE != 0 {
                    self.fifo_put(Entry {
                        byte: 0,
                        mark: false,
                        crc: true,
                    });
                } else {
                    self.iwm_config = val;
                }
            }
            3 => {
                self.params[self.param_index] = val;
                self.param_index = (self.param_index + 1) % 16;
            }
            4 => {
                self.phases = val;
                self.update_strobe();
            }
            5 => self.setup = val,
            6 => self.set_mode(self.mode & !val, now, disks),
            7 => self.set_mode(self.mode | val, now, disks),
            _ => {}
        }
    }

    fn fifo_put(&mut self, e: Entry) {
        if self.mode & MODE_WRITE != 0 && self.mode & MODE_CLEAR_FIFO == 0 && self.fifo.len() < 2 {
            self.fifo.push(e);
        }
    }

    fn set_mode(&mut self, new: u8, now: u64, disks: &mut Disks) {
        let old = self.mode;
        self.mode = new;
        // Any write of the mode register restarts the parameter RAM.
        self.param_index = 0;
        if new & MODE_CLEAR_FIFO != 0 {
            self.fifo.clear();
        }
        let running = |m: u8| m & MODE_ACTION != 0;
        if running(old) && (!running(new) || (old ^ new) & MODE_WRITE != 0) {
            self.end_run(disks);
        }
        if new & MODE_ISM == 0 {
            self.end_run(disks);
            self.ism = false;
            self.fifo.clear();
            self.update_strobe();
            return;
        }
        if running(new) && self.run.is_none() {
            self.start_run(now, disks);
        }
        self.update_strobe();
    }

    fn start_run(&mut self, now: u64, disks: &mut Disks) {
        let now_ns = self.ns(now);
        let Some(d) = self.selected() else {
            return;
        };
        let side = u8::from(self.sel);
        let track = self.drives[d].track;
        let writing = self.mode & MODE_WRITE != 0;
        let Some(t) = self.track(d, disks) else {
            // Nothing turns: a write still drains the FIFO, a read waits.
            self.run = Some(IsmRun {
                next_ns: now_ns + floppy::HD_BYTE_NS,
                drive: d,
                track,
                side,
                ..Default::default()
            });
            return;
        };
        let cell = t.cell_ns;
        let len = t.bytes.len();
        let pos = ((now_ns / cell) % len as u64) as usize;
        let current = if writing && t.mfm {
            t.sector_before(pos)
        } else {
            None
        };
        // The byte at `pos` is under the head now; the next one starts at
        // the next cell boundary.
        let next_ns = (now_ns / cell + 1) * cell;
        self.run = Some(IsmRun {
            next_ns,
            pos,
            drive: d,
            track,
            side,
            current,
            ..Default::default()
        });
        if writing {
            // The shifter takes its first byte at once.
            self.write_shift(disks);
        }
    }

    /// Bytes move between the FIFO and the disk up to `now`.
    fn ism_advance(&mut self, now: u64, disks: &mut Disks) {
        if self.mode & MODE_ACTION == 0 || self.run.is_none() {
            return;
        }
        let now_ns = self.ns(now);
        let writing = self.mode & MODE_WRITE != 0;
        let d = self.run.as_ref().map_or(0, |r| r.drive);
        let cell = match self.track(d, disks) {
            Some(t) => t.cell_ns,
            None => floppy::HD_BYTE_NS,
        };
        let mut steps = 0;
        while self.run.as_ref().is_some_and(|r| r.next_ns <= now_ns) {
            steps += 1;
            if steps > 4 * 12_500 {
                // Left running for whole turns: skip ahead.
                if let Some(r) = self.run.as_mut() {
                    r.next_ns = (now_ns / cell + 1) * cell;
                }
                if !writing {
                    self.error |= ERR_OVERRUN;
                }
                break;
            }
            if writing {
                self.write_shift(disks);
            } else {
                self.read_shift(disks);
            }
            if let Some(r) = self.run.as_mut() {
                r.next_ns += cell;
            }
        }
    }

    /// One byte comes off the disk into the FIFO (reading).
    fn read_shift(&mut self, disks: &mut Disks) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        let d = run.drive;
        let under_head = match self.track(d, disks) {
            Some(t) if t.mfm => {
                let len = t.bytes.len();
                let pos = run.pos % len;
                run.pos = (pos + 1) % len;
                let prev_mark = t.marks[(pos + len - 1) % len];
                let starts = t.marks[pos] && !prev_mark;
                let data = starts && t.data_starts.binary_search(&pos).is_ok();
                Some((t.bytes[pos], t.marks[pos], starts, data))
            }
            _ => None,
        };
        let entry = match under_head {
            Some((b, m, starts, data)) => {
                // Bytes flow from the start of the first field (a run of
                // marks) found after the action began.
                if starts {
                    run.synced = true;
                }
                if data {
                    self.blocks[d][0] += 1;
                }
                run.synced.then(|| {
                    if m && !run.last_mark {
                        run.crc = 0xFFFF;
                    }
                    run.last_mark = m;
                    run.crc = mfm::crc_step(run.crc, b);
                    Entry {
                        byte: b,
                        mark: m,
                        crc: run.crc != 0,
                    }
                })
            }
            _ => None,
        };
        if let Some(e) = entry {
            if self.mode & MODE_CLEAR_FIFO != 0 {
                // Held empty.
            } else if self.fifo.len() < 2 {
                self.fifo.push(e);
            } else {
                self.error |= ERR_OVERRUN;
            }
        }
        self.run = Some(run);
    }

    /// The shifter takes the next byte from the FIFO (writing).
    fn write_shift(&mut self, _disks: &mut Disks) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if self.fifo.is_empty() {
            self.error |= ERR_UNDERRUN;
            return;
        }
        let e = self.fifo.remove(0);
        let put = |run: &mut IsmRun, b: u8, m: bool| {
            if m && !run.wlast_mark {
                run.wcrc = 0xFFFF;
            }
            run.wlast_mark = m;
            run.wcrc = mfm::crc_step(run.wcrc, b);
            run.written.push((b, m));
        };
        if e.crc {
            let [hi, lo] = run.wcrc.to_be_bytes();
            put(run, hi, false);
            put(run, lo, false);
            // The CRC takes two byte times.
            run.next_ns += floppy::HD_BYTE_NS;
        } else {
            put(run, e.byte, e.mark);
        }
    }

    /// The action bit went off: a write is stored, a read just stops.
    fn end_run(&mut self, disks: &mut Disks) {
        let Some(run) = self.run.take() else {
            return;
        };
        if !run.written.is_empty() {
            self.store(
                run.drive,
                run.track,
                run.side,
                &run.written,
                run.current,
                disks,
            );
        }
    }
}

impl IwmWrite {
    /// The shifter takes the buffered byte at each byte time up to `now`; an
    /// empty buffer at that moment is an underrun, which ends the write.
    fn advance(&mut self, now_ns: u64) {
        while !self.underrun && self.next_ns <= now_ns {
            if self.full {
                self.full = false;
                self.next_ns += floppy::GCR_NIBBLE_NS;
            } else {
                self.underrun = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::floppy::gcr;

    const HZ: u32 = 7_833_600;

    /// A SWIM with a SuperDrive on each cable, the SE's way (PA4 high).
    fn swim() -> Swim {
        let mut s = Swim::new(HZ);
        s.drives = [FloppyDrive::new(true), FloppyDrive::new(true)];
        s.pa4_selects_internal = true;
        s.set_via_lines(false, true);
        s
    }

    /// Cycles for `us` microseconds.
    fn us(us: u64) -> u64 {
        us * u64::from(HZ) / 1_000_000
    }

    struct Rig {
        s: Swim,
        disks: [Option<Vec<u8>>; 2],
        now: u64,
    }

    impl Rig {
        fn new() -> Rig {
            Rig {
                s: swim(),
                disks: [None, None],
                now: 1000,
            }
        }
        fn rd(&mut self, reg: u8) -> u8 {
            self.now += 12;
            let [a, b] = &mut self.disks;
            let mut d = [a.as_mut(), b.as_mut()];
            self.s.read(reg, self.now, &mut d)
        }
        fn wr(&mut self, reg: u8, v: u8) {
            self.now += 12;
            let [a, b] = &mut self.disks;
            let mut d = [a.as_mut(), b.as_mut()];
            self.s.write(reg, v, self.now, &mut d);
        }
        fn insert(&mut self, slot: usize, image: Vec<u8>, wp: bool) {
            self.s.insert_disk(slot, image.len(), wp);
            self.disks[slot] = Some(image);
        }
        /// IWM: address drive register `r` (`CA2 CA1 CA0 SEL`).
        fn iwm_addr(&mut self, r: u8) {
            for (bit, line) in [(8u8, 2u8), (4, 1), (2, 0)] {
                self.rd(line * 2 + u8::from(r & bit != 0));
            }
            self.s.set_via_lines(r & 1 != 0, self.s.pa4);
        }
        /// IWM: the sense line of register `r` of the selected drive.
        fn iwm_sense(&mut self, r: u8) -> bool {
            self.iwm_addr(r);
            self.rd(13); // Q6 on
            let v = self.rd(14); // Q7 off: status
            self.rd(12);
            v & 0x80 != 0
        }
        /// IWM: a drive command (`CA1 CA0 SEL` = `addr`, CA2 = `ca2`).
        fn iwm_command(&mut self, addr: u8, ca2: bool) {
            self.iwm_addr(u8::from(ca2) << 3 | (addr & 6) | (addr & 1));
            self.rd(7);
            self.rd(6);
        }
        /// Switch to the ISM with the magic sequence.
        fn enter_ism_mode(&mut self) {
            self.rd(8); // enable off
            self.rd(13);
            for v in [0x57, 0x17, 0x57, 0x57] {
                self.wr(15, v);
            }
        }
        /// ISM: the sense of register `r` (`CA2 CA1 CA0 SEL`).
        fn ism_sense(&mut self, r: u8) -> bool {
            let p = (r >> 3) << 2 | ((r >> 2) & 1) << 1 | ((r >> 1) & 1);
            self.s.set_via_lines(r & 1 != 0, self.s.pa4);
            self.wr(4, 0xF0 | p);
            self.rd(15) & 0x08 != 0
        }
        fn ism_command(&mut self, addr: u8, ca2: bool) {
            let p = u8::from(ca2) << 2 | (addr >> 2 & 1) << 1 | (addr >> 1 & 1);
            self.s.set_via_lines(addr & 1 != 0, self.s.pa4);
            self.wr(4, 0xF0 | p);
            self.wr(4, 0xF8 | p);
            self.wr(4, 0xF0 | p);
        }
    }

    #[test]
    fn the_magic_sequence_switches_to_the_ism_and_zeroes_bit_6_switches_back() {
        let mut r = Rig::new();
        r.rd(8);
        r.rd(13);
        // A wrong order stays an IWM.
        for v in [0x57, 0x57, 0x17, 0x57] {
            r.wr(15, v);
        }
        assert!(!r.s.is_ism());
        assert_eq!(r.s.iwm_mode(), 0x17, "the IWM keeps the mode's low 5 bits");
        // Writes with the drive enabled go to the disk, not the mode.
        r.rd(9);
        for v in [0x57, 0x17, 0x57, 0x57] {
            r.wr(15, v);
        }
        assert!(!r.s.is_ism());
        r.rd(14);
        r.enter_ism_mode();
        assert!(r.s.is_ism());
        // The phase register reads back what was written (the driver's test).
        for v in [0xF5, 0xF6, 0xF7] {
            r.wr(4, v);
            assert_eq!(r.rd(12), v);
        }
        assert_eq!(r.rd(14) & MODE_ISM, MODE_ISM);
        // Parameters: written and read back in order from the start.
        r.wr(6, 0x38);
        for k in 0..16 {
            r.wr(3, k * 3);
        }
        r.wr(6, 0x38);
        assert!((0..16).all(|k| r.rd(11) == k * 3));
        r.wr(5, 0x20);
        assert_eq!(r.rd(13), 0x20);
        r.wr(6, 0xF8);
        assert!(!r.s.is_ism());
        // Back in the IWM: the status register shows the mode again.
        r.rd(13);
        assert_eq!(r.rd(14) & 0x1F, 0x17);
    }

    #[test]
    fn drives_are_told_apart_and_report_their_disks_in_both_modes() {
        let mut r = Rig::new();
        r.insert(0, vec![0; 1_474_560], false);
        r.insert(1, vec![0; 819_200], true);
        // IWM, drive 1 (select line clear, PA4 high): the internal drive.
        r.rd(10);
        r.rd(9);
        assert!(!r.iwm_sense(0xE), "internal drive installed");
        assert!(!r.iwm_sense(0x1), "disk in");
        assert!(r.iwm_sense(0x3), "not protected");
        assert!(!r.iwm_sense(0xF), "high density");
        assert!(r.iwm_sense(0xA), "a SuperDrive");
        // PA4 low: the lower internal drive, not fitted.
        r.s.set_via_lines(false, false);
        assert!(r.iwm_sense(0xE), "no lower internal drive");
        r.s.set_via_lines(false, true);
        // Drive 2: the external drive.
        r.rd(11);
        assert!(!r.iwm_sense(0xE), "external drive installed");
        assert!(!r.iwm_sense(0x3), "write protected");
        assert!(r.iwm_sense(0xF), "double density");
        // Empty it: no disk, nothing protected.
        r.s.remove_disk(1);
        r.disks[1] = None;
        assert!(r.iwm_sense(0x1), "no disk");
        // The enable off: no drive answers, the line floats high.
        r.rd(8);
        assert!(r.iwm_sense(0xE));
        // The ISM: drive 1 by mode bit 1, drive 2 by bit 2, with the motor bit.
        r.enter_ism_mode();
        r.wr(7, MODE_MOTOR | MODE_DRIVE1);
        assert!(!r.ism_sense(0xE) && !r.ism_sense(0x1) && !r.ism_sense(0xF));
        r.wr(6, MODE_DRIVE1);
        r.wr(7, MODE_DRIVE2);
        assert!(!r.ism_sense(0xE) && r.ism_sense(0x1), "external: empty");
        r.wr(6, MODE_MOTOR);
        assert!(r.ism_sense(0xE), "nothing enabled");
        // Disconnected: the external drive is not installed.
        r.s.drives[1].connected = false;
        r.wr(7, MODE_MOTOR);
        assert!(r.ism_sense(0xE));
    }

    #[test]
    fn an_eject_command_empties_the_drive_and_tells_the_machine() {
        let mut r = Rig::new();
        r.insert(1, vec![0; 819_200], false);
        r.rd(11);
        r.rd(9);
        r.iwm_command(6, true);
        assert_eq!(r.s.take_eject(), Some(1));
        assert_eq!(r.s.take_eject(), None);
        assert!(r.iwm_sense(0x1), "empty");
    }

    /// Read nibbles from the IWM's data register as the driver does (each
    /// read either a fresh nibble with bit 7 set, or 0) until `count` have
    /// been seen after the address mark `D5 AA 96`.
    fn gcr_read_after(r: &mut Rig, mark: [u8; 3], count: usize) -> Vec<u8> {
        let mut seen = Vec::new();
        let mut found = false;
        let mut out = Vec::new();
        for _ in 0..2_000_000 {
            r.now += 30;
            let v = r.rd(12);
            if v & 0x80 == 0 {
                continue;
            }
            if found {
                out.push(v);
                if out.len() == count {
                    return out;
                }
                continue;
            }
            seen.push(v);
            if seen.len() >= 3 && seen[seen.len() - 3..] == mark {
                found = true;
            }
        }
        panic!("no mark {mark:02X?} found");
    }

    fn gcr_image() -> Vec<u8> {
        let f = DiskFormat::Gcr800K;
        let mut image = vec![0u8; 819_200];
        for s in 0..f.sectors(2) {
            let at = f.offset(2, 1, s);
            for k in 0..512 {
                image[at + k] = (s * 16 + k) as u8;
            }
        }
        image
    }

    /// A rig in IWM mode with an 800K disk in drive 1, spinning, the head
    /// on track 2, side 1.
    fn gcr_rig() -> Rig {
        let mut r = Rig::new();
        r.insert(0, gcr_image(), false);
        r.rd(10);
        r.rd(9); // drive 1 enabled
        r.iwm_command(4, false); // motor on
        r.iwm_command(0, false); // toward the centre
        r.iwm_command(2, false);
        r.iwm_command(2, false);
        assert_eq!(r.s.drives[0].track, 2);
        r.s.set_via_lines(true, true);
        r.iwm_addr(0x9); // upper head
        r.rd(14);
        r.rd(12); // Q6, Q7 off: data
        r
    }

    #[test]
    fn gcr_address_and_data_fields_come_off_the_disk_in_time() {
        let mut r = gcr_rig();
        // Address fields: find sector 3's.
        let mut sector = None;
        for _ in 0..40 {
            let a = gcr_read_after(&mut r, [0xD5, 0xAA, 0x96], 7);
            let v: Vec<u8> = a[..5].iter().map(|&n| gcr::value_of(n).unwrap()).collect();
            assert_eq!(v[0], 2, "track");
            assert_eq!(v[2], 0x20, "side 1");
            assert_eq!(v[3], 0x22, "800K format");
            assert_eq!(v[4], v[0] ^ v[1] ^ v[2] ^ v[3], "checksum");
            assert_eq!(a[5..], [0xDE, 0xAA]);
            if v[1] == 3 {
                sector = Some(3);
                break;
            }
        }
        assert_eq!(sector, Some(3));
        // Its data field follows.
        let d = gcr_read_after(&mut r, [0xD5, 0xAA, 0xAD], 1 + 703);
        assert_eq!(gcr::value_of(d[0]), Some(3));
        let data = gcr::decode_sector(&d[1..]).expect("checksum holds");
        assert!(data[..12].iter().all(|&b| b == 0), "no tags");
        assert!((0..512).all(|k| data[12 + k] == (3 * 16 + k) as u8));
        assert!(r.s.blocks[0][0] >= 1, "a block read is counted");
    }

    #[test]
    fn a_slow_reader_loses_nibbles_and_a_repeated_read_has_bit_7_clear() {
        let mut r = gcr_rig();
        r.now += us(1000);
        let first = r.rd(12);
        assert!(first & 0x80 != 0);
        assert_eq!(r.rd(12), 0, "already read");
        // Wait 10 nibbles: one read sees one nibble, nine are lost.
        r.now += us(160);
        assert!(r.rd(12) & 0x80 != 0);
        assert_eq!(r.rd(12), 0);
    }

    /// Write `stream` through the IWM as the driver does, waiting on the
    /// handshake for each byte, then end the write (Q7 off) and go back
    /// to reading data.
    fn iwm_write_stream(r: &mut Rig, stream: &[u8]) {
        r.rd(13); // Q6 on
        let mut first = true;
        for &n in stream {
            if !first {
                r.rd(12); // Q6 off: handshake (Q7 is on)
                let mut tries = 0;
                while r.rd(12) & 0x80 == 0 {
                    r.now += 8;
                    tries += 1;
                    assert!(tries < 100);
                }
                r.rd(13);
            }
            r.wr(15, n); // Q7 on: data (writes)
            first = false;
        }
        // Handshake: no underrun.
        r.rd(12);
        while r.rd(12) & 0x80 == 0 {
            r.now += 8;
        }
        assert!(r.rd(12) & 0x40 != 0, "no underrun");
        r.rd(14); // Q7 off: the write ends
    }

    #[test]
    fn a_gcr_sector_written_through_the_iwm_lands_in_the_image() {
        let mut r = gcr_rig();
        let mut data = [0u8; gcr::SECTOR_BYTES];
        for (k, b) in data[12..].iter_mut().enumerate() {
            *b = 0xA0 ^ k as u8;
        }
        let mut stream = vec![0xFF, 0x3F, 0xCF, 0xF3, 0xFC, 0xFF, 0xD5, 0xAA, 0xAD];
        stream.push(gcr::NIBBLES[7]);
        stream.extend(gcr::encode_sector(&data));
        stream.extend([0xDE, 0xAA, 0xFF, 0xFF]);
        iwm_write_stream(&mut r, &stream);
        let f = DiskFormat::Gcr800K;
        let at = f.offset(2, 1, 7);
        assert_eq!(r.disks[0].as_ref().unwrap()[at..at + 512], data[12..]);
        assert_eq!(r.s.blocks[0][1], 1);
        // The neighbours are untouched.
        let next = f.offset(2, 1, 8);
        assert_eq!(r.disks[0].as_ref().unwrap()[next], 8 * 16);
    }

    /// A format of track 2, side 1 as the SE FDHD's driver writes one: a
    /// long run of syncs, then the twelve sectors in their 2:1 order, a
    /// little more than one turn in all. Read back straight after, the
    /// first address field is sector 0's, after the syncs its tail left.
    #[test]
    fn after_a_gcr_format_the_first_sector_written_comes_round_first() {
        let mut r = gcr_rig();
        let lead = 1200;
        let mut stream = vec![0xFF; lead];
        let fmt = gcr::format_byte(true);
        for s in gcr::interleave(12) {
            stream.extend([0xFF; 30]);
            stream.extend(gcr::address_field(2, 1, s, fmt));
            stream.extend([0xFF; 8]);
            stream.extend([0xD5, 0xAA, 0xAD, gcr::NIBBLES[usize::from(s)]]);
            stream.extend(gcr::encode_sector(&[0; gcr::SECTOR_BYTES]));
            stream.extend([0xDE, 0xAA, 0xFF]);
        }
        let len = DiskFormat::Gcr800K.track_len(2);
        assert!(stream.len() > len && stream.len() - len < lead + 30);
        iwm_write_stream(&mut r, &stream);
        assert_eq!(r.s.blocks[0][1], 12, "every sector stored");
        // Count the nibble times to the next address field.
        let start = r.now;
        let a = gcr_read_after(&mut r, [0xD5, 0xAA, 0x96], 2);
        assert_eq!(gcr::value_of(a[1]), Some(0), "sector 0 first");
        let nibbles = (r.now - start) * 1_000_000_000 / u64::from(HZ) / floppy::GCR_NIBBLE_NS;
        let left = (lead + 30 - (stream.len() - len)) as u64;
        assert!(
            nibbles.abs_diff(left) < 12,
            "{nibbles} nibble times, not {left}"
        );
    }

    #[test]
    fn a_write_left_starving_underruns() {
        let mut r = gcr_rig();
        r.rd(13);
        r.wr(15, 0xFF);
        r.now += us(200);
        r.rd(12);
        assert_eq!(r.rd(12) & 0x40, 0, "underrun");
        r.rd(14);
    }

    fn mfm_image() -> Vec<u8> {
        let f = DiskFormat::Mfm1440K;
        let mut image = vec![0u8; 1_474_560];
        for s in 0..18 {
            let at = f.offset(1, 0, s);
            for k in 0..512 {
                image[at + k] = (s * 5 + k) as u8;
            }
        }
        image
    }

    /// The ISM with a 1.44 MB disk in drive 1 in MFM mode, spinning, on
    /// track 1, side 0.
    fn mfm_rig() -> Rig {
        let mut r = Rig::new();
        r.insert(0, mfm_image(), false);
        r.enter_ism_mode();
        r.wr(7, MODE_MOTOR | MODE_DRIVE1);
        r.ism_command(4, false); // motor
        r.ism_command(3, false); // MFM mode
        r.ism_command(0, false);
        r.ism_command(2, false); // track 1
        assert_eq!(r.s.drives[0].track, 1);
        assert!(r.ism_sense(0xB), "MFM mode");
        r.s.set_via_lines(false, true);
        r
    }

    /// ISM: start a read and take `n` bytes through the mark register,
    /// with the handshake seen for each.
    fn ism_read(r: &mut Rig, n: usize) -> Vec<(u8, u8)> {
        r.rd(10);
        r.wr(6, MODE_WRITE | MODE_ACTION);
        r.wr(7, MODE_CLEAR_FIFO);
        r.wr(6, MODE_CLEAR_FIFO);
        r.wr(7, MODE_ACTION);
        let mut out = Vec::new();
        for _ in 0..n {
            let mut tries = 0;
            let h = loop {
                let h = r.rd(15);
                if h & 0x80 != 0 {
                    break h;
                }
                r.now += 10;
                tries += 1;
                assert!(tries < 200_000, "no byte");
            };
            out.push((r.rd(9), h));
        }
        out
    }

    /// ISM: read fields until one whose address mark is `am`, as the
    /// driver does (a mismatch restarts the read).
    fn ism_field(r: &mut Rig, am: u8, n: usize) -> Vec<(u8, u8)> {
        for _ in 0..100 {
            let b = ism_read(r, n);
            if b[3].0 == am {
                return b;
            }
            r.wr(6, MODE_ACTION);
        }
        panic!("no field with mark {am:02X}");
    }

    #[test]
    fn the_ism_reads_an_id_field_from_its_first_mark_with_a_good_crc() {
        let mut r = mfm_rig();
        // The first field after the start may be the index mark's.
        let first = ism_read(&mut r, 4);
        assert!(first[..3].iter().all(|e| e.1 & 1 != 0), "starts on marks");
        assert!(matches!(first[3].0, 0xFC | 0xFE | 0xFB));
        r.wr(6, MODE_ACTION);
        let b = ism_field(&mut r, 0xFE, 10);
        let bytes: Vec<u8> = b.iter().map(|e| e.0).collect();
        assert_eq!(
            bytes[..4],
            [0xA1, 0xA1, 0xA1, 0xFE],
            "an ID field from its marks"
        );
        assert!(b[..3].iter().all(|e| e.1 & 1 != 0), "marks flagged");
        assert_eq!(b[3].1 & 1, 0);
        assert_eq!(bytes[4..6], [1, 0], "cylinder 1, head 0");
        assert_eq!(bytes[7], 2, "512-byte sectors");
        assert_eq!(b[9].1 & 0x22, 0, "CRC good, no error, at the last CRC byte");
        assert_ne!(b[8].1 & 0x02, 0, "the CRC is not yet zero a byte earlier");
        r.wr(6, MODE_ACTION);
        // The data field next.
        let sector = bytes[6];
        let d = ism_read(&mut r, 4 + 512 + 2);
        assert_eq!(
            d[..4].iter().map(|e| e.0).collect::<Vec<_>>(),
            [0xA1, 0xA1, 0xA1, 0xFB]
        );
        let s = usize::from(sector) - 1;
        assert!((0..512).all(|k| d[4 + k].0 == (s * 5 + k) as u8));
        assert_eq!(d[517].1 & 0x22, 0);
        r.wr(6, MODE_ACTION);
        assert_eq!(r.rd(10), 0, "no overrun");
        assert!(r.s.blocks[0][0] >= 1);
    }

    #[test]
    fn a_slow_ism_reader_overruns() {
        let mut r = mfm_rig();
        ism_read(&mut r, 4);
        r.now += us(200);
        r.rd(9);
        let e = r.rd(10);
        assert_ne!(e & ERR_OVERRUN, 0);
    }

    #[test]
    fn an_mfm_sector_written_through_the_ism_lands_in_the_image() {
        let mut r = mfm_rig();
        // Read an ID field, as the driver does before it writes.
        let id = ism_field(&mut r, 0xFE, 10);
        let sector = id[6].0;
        r.wr(6, MODE_ACTION);
        // Write: clear errors, write mode, clear the FIFO, two bytes, go.
        r.rd(10);
        r.wr(6, MODE_WRITE | MODE_ACTION);
        r.wr(7, MODE_WRITE);
        r.wr(7, MODE_CLEAR_FIFO);
        r.wr(6, MODE_CLEAR_FIFO);
        r.wr(0, 0);
        r.wr(0, 0);
        r.wr(7, MODE_ACTION);
        let put = |r: &mut Rig, reg: u8, v: u8| {
            let mut tries = 0;
            while r.rd(15) & 0x80 == 0 {
                r.now += 10;
                tries += 1;
                assert!(tries < 1000);
            }
            r.wr(reg, v);
        };
        for _ in 0..10 {
            put(&mut r, 0, 0);
        }
        for _ in 0..3 {
            put(&mut r, 1, 0xA1);
        }
        put(&mut r, 0, 0xFB);
        for k in 0..512 {
            put(&mut r, 0, (k as u8) ^ 0x3C);
        }
        put(&mut r, 2, 0);
        for _ in 0..4 {
            put(&mut r, 0, 0x4E);
        }
        assert_eq!(r.rd(15) & 0x20, 0, "no underrun");
        r.wr(6, MODE_WRITE | MODE_ACTION);
        let f = DiskFormat::Mfm1440K;
        let at = f.offset(1, 0, usize::from(sector) - 1);
        let img = r.disks[0].as_ref().unwrap();
        assert!((0..512).all(|k| img[at + k] == (k as u8) ^ 0x3C));
        assert_eq!(r.s.blocks[0][1], 1);
        // Read back through the controller.
        loop {
            let id = ism_field(&mut r, 0xFE, 10);
            r.wr(6, MODE_ACTION);
            if id[6].0 == sector {
                break;
            }
        }
        let d = ism_read(&mut r, 518);
        assert!((0..512).all(|k| d[4 + k].0 == (k as u8) ^ 0x3C));
        assert_eq!(d[517].1 & 0x22, 0, "its CRC holds");
    }

    #[test]
    fn a_damaged_mfm_field_reports_a_crc_error() {
        let mut r = mfm_rig();
        // Spoil the track as laid out: flip a byte of every ID field's cylinder.
        let [a, b] = &mut r.disks;
        let d = [a.as_mut(), b.as_mut()];
        assert!(r.s.track(0, &d).is_some());
        let t = r.s.cache[0].as_mut().unwrap();
        for (at, _) in t.ids.clone() {
            t.bytes[at + 4] ^= 0x40;
        }
        let b = ism_field(&mut r, 0xFE, 10);
        assert_ne!(b[9].1 & 0x02, 0, "CRC error at the end of the field");
    }

    #[test]
    fn the_index_pulse_shows_in_mfm_mode_once_a_turn() {
        let mut r = mfm_rig();
        let mut highs = 0;
        let mut last = false;
        for _ in 0..30_000 {
            r.now += us(15);
            let s = r.ism_sense(0x8);
            if s && !last {
                highs += 1;
            }
            last = s;
        }
        // 30,000 x ~15 us = ~0.45 s at 300 rpm: two or three turns.
        assert!((2..=3).contains(&highs), "{highs}");
    }

    #[test]
    fn a_saved_controller_reloads() {
        let mut r = mfm_rig();
        ism_read(&mut r, 3);
        let bytes = postcard::to_stdvec(&r.s).unwrap();
        let back: Swim = postcard::from_bytes(&bytes).unwrap();
        assert!(back.is_ism());
        assert_eq!(back.drives[0].track, 1);
    }
}
