//! A 3.5-inch Sony floppy drive and the disks in it, as a floppy controller
//! sees them: the drive's status lines and commands, and the stream of
//! nibbles (GCR) or bytes (MFM) passing under the head.
//!
//! The disk image stays with the machine (a plain run of 512-byte blocks);
//! the drive knows its format from its size and lays out one track at a
//! time from it ([`Track::build`]). What a controller writes is collected
//! as a stream and stored back into the image block by block when the
//! write ends ([`store_written`]): the image is always the disk's contents.
//!
//! ## The drive's registers
//!
//! The controller addresses a register with the phase lines CA0-CA2 and
//! the head-select line SEL (VIA PA5 on the compact Macs) and reads it on
//! the sense line. Numbered `CA2 CA1 CA0 SEL` (as [`FloppyDrive::sense`]
//! takes them):
//!
//! | reg | reads | | reg | reads |
//! |---|---|---|---|---|
//! | 0 | step direction (1 = toward track 0) | | 8 | lower head data (index pulse in MFM mode) |
//! | 1 | 0 = disk in place | | 9 | upper head data (index pulse in MFM mode) |
//! | 2 | 0 = stepping | | A | 1 = SuperDrive (FDHD) |
//! | 3 | 0 = write protected | | B | 1 = MFM mode (SuperDrive) |
//! | 4 | 0 = spindle motor on | | C | 1 = two-sided drive |
//! | 5 | 0 = head at track 0 | | D | 0 = ready |
//! | 6 | 1 = disk switched | | E | 0 = drive installed |
//! | 7 | tachometer (60 pulses a turn) | | F | 0 = high-density disk (SuperDrive) |
//!
//! A command is latched by a pulse on LSTRB (phase 3): its address is
//! `CA1 CA0 SEL` and CA2 is its value ([`FloppyDrive::command`]):
//! 0 step direction, 1 (CA2 = 1) clear disk switched, 2 (CA2 = 0) step,
//! 3 MFM (0) or GCR (1) mode, 4 motor on (0) or off (1), 6 (CA2 = 1) eject.
//!
//! These were read off the SE FDHD's and Classic's `.Sony` driver
//! (`$435154`, the register addressing, and its callers: drive probe,
//! seek, recalibrate, motor and mode switching, disk-insert poll).

pub mod gcr;
pub mod mfm;

/// Nanoseconds a GCR nibble takes under the head (8 cells of 2 us).
pub const GCR_NIBBLE_NS: u64 = 16_000;
/// Nanoseconds of an MFM byte at 500 kbit/s (high density).
pub const HD_BYTE_NS: u64 = 16_000;
/// Nanoseconds of an MFM byte at 250 kbit/s (double density).
pub const DD_BYTE_NS: u64 = 32_000;

/// What kind of disk an image is, from its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DiskFormat {
    /// 400K: one side, GCR, 8 to 12 sectors a track by zone.
    Gcr400K,
    /// 800K: two sides of the 400K layout.
    Gcr800K,
    /// 720K: MFM, double density, 9 sectors a track and side.
    Mfm720K,
    /// 1.44 MB: MFM, high density, 18 sectors a track and side.
    Mfm1440K,
}

pub const TRACKS: u8 = 80;

impl DiskFormat {
    /// The format of an image of `len` bytes: the four standard sizes,
    /// anything else by the smallest that holds it (a short image reads as
    /// zeros past its end).
    pub fn from_len(len: usize) -> DiskFormat {
        match len {
            737_280 => DiskFormat::Mfm720K,
            0..=409_600 => DiskFormat::Gcr400K,
            409_601..=819_200 => DiskFormat::Gcr800K,
            _ => DiskFormat::Mfm1440K,
        }
    }

    pub fn is_mfm(self) -> bool {
        matches!(self, DiskFormat::Mfm720K | DiskFormat::Mfm1440K)
    }

    /// A high-density disk (the SuperDrive's HD sensor sees the hole).
    pub fn is_hd(self) -> bool {
        self == DiskFormat::Mfm1440K
    }

    pub fn sides(self) -> u8 {
        if self == DiskFormat::Gcr400K {
            1
        } else {
            2
        }
    }

    /// Sectors on each side of `track`.
    pub fn sectors(self, track: u8) -> usize {
        match self {
            DiskFormat::Gcr400K | DiskFormat::Gcr800K => 12 - usize::from(track.min(79) / 16),
            DiskFormat::Mfm720K => 9,
            DiskFormat::Mfm1440K => 18,
        }
    }

    /// Byte offset in the image of block `sector` (from 0) of `track`, `side`.
    pub fn offset(self, track: u8, side: u8, sector: usize) -> usize {
        let sides = usize::from(self.sides());
        let before: usize = (0..track).map(|t| self.sectors(t) * sides).sum();
        512 * (before + usize::from(side) * self.sectors(track) + sector)
    }

    /// Nanoseconds one nibble or byte takes under the head.
    pub fn cell_ns(self) -> u64 {
        match self {
            DiskFormat::Gcr400K | DiskFormat::Gcr800K => GCR_NIBBLE_NS,
            DiskFormat::Mfm720K => DD_BYTE_NS,
            DiskFormat::Mfm1440K => HD_BYTE_NS,
        }
    }

    /// Revolutions a minute on `track`: the 800K drive's five speed zones
    /// in GCR, 300 in MFM.
    pub fn rpm(self, track: u8) -> u64 {
        if self.is_mfm() {
            300
        } else {
            [394, 429, 472, 525, 590][usize::from(track.min(79) / 16)]
        }
    }

    /// Nibbles or bytes round `track`.
    pub fn track_len(self, track: u8) -> usize {
        (60_000_000_000 / self.rpm(track) / self.cell_ns()) as usize
    }
}

/// A disk in a drive: what the drive can tell about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Disk {
    pub format: DiskFormat,
    pub write_protected: bool,
}

/// One 3.5-inch drive: its mechanism and the disk in it (not the disk's
/// contents, which the machine keeps).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct FloppyDrive {
    /// The drive is there (cabled): "drive installed" reads 0.
    pub connected: bool,
    /// An FDHD SuperDrive (reads 1.44 MB MFM disks) rather than an 800K drive.
    pub superdrive: bool,
    pub disk: Option<Disk>,
    /// The head's track, 0 to 79.
    pub track: u8,
    /// Step direction: toward track 0.
    pub step_out: bool,
    /// The spindle motor is on.
    pub motor: bool,
    /// A disk went in since the driver last cleared the flag.
    pub switched: bool,
    /// The SuperDrive is in MFM mode (else GCR).
    pub mfm_mode: bool,
    /// The drive has pushed its disk out; the machine takes the image.
    pub ejected: bool,
    /// Bumped whenever the disk changes (keys the track cache).
    pub media_gen: u32,
}

impl FloppyDrive {
    /// A connected drive: an FDHD SuperDrive or an 800K drive.
    pub fn new(superdrive: bool) -> Self {
        FloppyDrive {
            connected: true,
            superdrive,
            ..Default::default()
        }
    }

    /// Put a disk in (or replace one).
    pub fn insert(&mut self, format: DiskFormat, write_protected: bool) {
        self.disk = Some(Disk {
            format,
            write_protected,
        });
        self.switched = true;
        self.ejected = false;
        self.media_gen = self.media_gen.wrapping_add(1);
    }

    /// Take the disk out (by hand, or after the drive's eject).
    pub fn remove(&mut self) {
        self.disk = None;
        self.motor = false;
        self.media_gen = self.media_gen.wrapping_add(1);
    }

    /// The disk spins under the head: the controller can read it.
    pub fn spinning(&self) -> bool {
        self.connected && self.motor && self.disk.is_some()
    }

    /// The tachometer: 60 pulses a revolution.
    fn tach(&self, now_ns: u64) -> bool {
        let rpm = self.disk.map_or(300, |d| d.format.rpm(self.track));
        (u128::from(now_ns) * u128::from(rpm) * 120 / 60_000_000_000) & 1 != 0
    }

    /// The index pulse, about a millisecond at the start of each turn.
    pub fn index(&self, now_ns: u64) -> bool {
        let rev = 60_000_000_000 / self.disk.map_or(300, |d| d.format.rpm(self.track));
        now_ns % rev < 1_000_000
    }

    /// The sense line for register `reg` (`CA2 CA1 CA0 SEL`), true = high.
    /// A drive that is not there reads high on every register.
    pub fn sense(&self, reg: u8, now_ns: u64) -> bool {
        if !self.connected {
            return true;
        }
        let disk = self.disk;
        match reg & 0xF {
            0x0 => self.step_out,
            0x1 => disk.is_none(),
            0x2 => true, // stepping finishes at once
            0x3 => disk.is_none_or(|d| !d.write_protected),
            0x4 => !self.motor,
            0x5 => self.track != 0,
            0x6 => self.switched,
            0x7 => self.tach(now_ns),
            0x8 | 0x9 => self.mfm_mode && self.spinning() && self.index(now_ns),
            0xA => self.superdrive,
            0xB => self.superdrive && self.mfm_mode,
            0xC => true, // two-sided mechanism
            0xD => !(self.motor && disk.is_some()),
            0xE => false, // installed
            0xF => !(self.superdrive && disk.is_some_and(|d| d.format.is_hd())),
            _ => true,
        }
    }

    /// A command latched by LSTRB: `addr` is `CA1 CA0 SEL`, `ca2` its value.
    pub fn command(&mut self, addr: u8, ca2: bool) {
        if !self.connected {
            return;
        }
        match (addr & 7, ca2) {
            (0, dir) => self.step_out = dir,
            (1, true) => self.switched = false,
            (2, false) => {
                self.track = if self.step_out {
                    self.track.saturating_sub(1)
                } else {
                    (self.track + 1).min(TRACKS - 1)
                };
            }
            (3, gcr) if self.superdrive => self.mfm_mode = !gcr,
            (4, off) => self.motor = !off,
            (6, true) if self.disk.is_some() => {
                self.remove();
                self.ejected = true;
            }
            _ => {}
        }
    }
}

/// One side of one track laid out: nibbles (GCR) or bytes with marks (MFM).
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub bytes: Vec<u8>,
    /// MFM: which bytes are marks (empty for GCR).
    pub marks: Vec<bool>,
    /// Nanoseconds per entry.
    pub cell_ns: u64,
    pub mfm: bool,
    /// Each address field: (index of its first byte, its sector; MFM
    /// sectors count from 1, GCR from 0).
    pub ids: Vec<(usize, u8)>,
    /// Index of each data field's mark (GCR: of the `AD`; MFM: of its
    /// first `A1`), to count sectors read.
    pub data_starts: Vec<usize>,
    /// (drive's media generation, track, side): what this was built from.
    pub key: (u32, u8, u8),
}

/// Sync nibbles between a GCR address field and its data field.
const GCR_GAP2: usize = 8;

impl Track {
    /// Lay out `track`, `side` of a `format` disk from `image`. Blocks past
    /// the end of a short image read as zeros.
    pub fn build(format: DiskFormat, image: &[u8], track: u8, side: u8) -> Track {
        let side = side.min(format.sides() - 1);
        let n = format.sectors(track);
        let block = |s: usize| -> Vec<u8> {
            let at = format.offset(track, side, s);
            let mut b = vec![0u8; 512];
            if let Some(src) = image.get(at..) {
                let k = src.len().min(512);
                b[..k].copy_from_slice(&src[..k]);
            }
            b
        };
        let len = format.track_len(track);
        if format.is_mfm() {
            let secs: Vec<Vec<u8>> = (0..n).map(block).collect();
            let refs: Vec<&[u8]> = secs.iter().map(Vec::as_slice).collect();
            let t = mfm::build_track(track, side, &refs, len);
            return Track {
                bytes: t.bytes,
                marks: t.marks,
                cell_ns: format.cell_ns(),
                mfm: true,
                ids: t.ids,
                data_starts: t.data,
                key: (0, track, side),
            };
        }
        // GCR: each sector is a sync gap, the address field, a short gap,
        // the data field; the sectors share the turn evenly.
        const FIELDS: usize = 10 + GCR_GAP2 + 3 + 1 + 703 + 3;
        let gap1 = (len / n).saturating_sub(FIELDS).max(6);
        let fmt = gcr::format_byte(format.sides() == 2);
        let mut bytes = Vec::with_capacity(len);
        let mut data_starts = Vec::with_capacity(n);
        let mut ids = Vec::with_capacity(n);
        for s in gcr::interleave(n) {
            bytes.extend(std::iter::repeat_n(0xFF, gap1));
            ids.push((bytes.len(), s));
            bytes.extend(gcr::address_field(track, side, s, fmt));
            bytes.extend(std::iter::repeat_n(0xFF, GCR_GAP2));
            bytes.extend([0xD5, 0xAA]);
            data_starts.push(bytes.len());
            bytes.push(0xAD);
            bytes.push(gcr::NIBBLES[usize::from(s)]);
            let mut payload = [0u8; gcr::SECTOR_BYTES];
            payload[12..].copy_from_slice(&block(usize::from(s)));
            bytes.extend(gcr::encode_sector(&payload));
            bytes.extend([0xDE, 0xAA, 0xFF]);
        }
        if bytes.len() < len {
            bytes.resize(len, 0xFF);
        }
        Track {
            bytes,
            marks: Vec::new(),
            cell_ns: GCR_NIBBLE_NS,
            mfm: false,
            ids,
            data_starts,
            key: (0, track, side),
        }
    }

    /// The sector whose ID field last passed before index `at` (MFM).
    pub fn sector_before(&self, at: usize) -> Option<u8> {
        self.ids
            .iter()
            .rev()
            .find(|&&(i, _)| i < at)
            .or(self.ids.last())
            .map(|&(_, r)| r)
    }
}

/// What a controller wrote in one go, stored into `image`: the data fields
/// in it, each to its block on `track`, `side`. GCR fields name their
/// sector; an MFM field takes it from an ID field written before it (a
/// format) or `current` (the sector the head was on when the write began).
/// Returns the number of blocks stored.
pub fn store_written(
    format: DiskFormat,
    image: &mut [u8],
    track: u8,
    side: u8,
    written: &[(u8, bool)],
    current: Option<u8>,
) -> u32 {
    let side = side.min(format.sides() - 1);
    let n = format.sectors(track);
    let mut stored = 0;
    let mut put = |s: usize, data: &[u8]| {
        if s >= n {
            return;
        }
        let at = format.offset(track, side, s);
        if let Some(dst) = image.get_mut(at..at + 512) {
            dst.copy_from_slice(&data[..512]);
            stored += 1;
        }
    };
    if format.is_mfm() {
        for (r, data) in mfm::find_data_fields(written, current) {
            if r >= 1 {
                put(usize::from(r) - 1, &data);
            }
        }
    } else {
        let nibbles: Vec<u8> = written.iter().map(|&(b, _)| b).collect();
        for (s, data) in gcr::find_data_fields(&nibbles) {
            put(usize::from(s), &data[12..]);
        }
    }
    stored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_follow_the_image_size() {
        assert_eq!(DiskFormat::from_len(409_600), DiskFormat::Gcr400K);
        assert_eq!(DiskFormat::from_len(819_200), DiskFormat::Gcr800K);
        assert_eq!(DiskFormat::from_len(737_280), DiskFormat::Mfm720K);
        assert_eq!(DiskFormat::from_len(1_474_560), DiskFormat::Mfm1440K);
        // Block counts: 400K, 800K, 720K and 1.44 MB.
        for (f, blocks) in [
            (DiskFormat::Gcr400K, 800),
            (DiskFormat::Gcr800K, 1600),
            (DiskFormat::Mfm720K, 1440),
            (DiskFormat::Mfm1440K, 2880),
        ] {
            assert_eq!(f.offset(TRACKS, 0, 0), blocks * 512, "{f:?}");
        }
        // The zones: 12 sectors on the outer tracks, 8 on the inner.
        assert_eq!(DiskFormat::Gcr800K.sectors(0), 12);
        assert_eq!(DiskFormat::Gcr800K.sectors(79), 8);
        assert_eq!(DiskFormat::Gcr800K.offset(1, 1, 3), 512 * (24 + 12 + 3));
    }

    #[test]
    fn a_gcr_track_fits_its_turn_and_carries_every_sector() {
        let mut image = vec![0u8; 819_200];
        let f = DiskFormat::Gcr800K;
        for t in [0u8, 17, 40, 63, 79] {
            for side in 0..2 {
                for s in 0..f.sectors(t) {
                    let at = f.offset(t, side, s);
                    image[at] = t;
                    image[at + 1] = side;
                    image[at + 2] = s as u8;
                }
                let tr = Track::build(f, &image, t, side);
                assert_eq!(tr.bytes.len(), f.track_len(t), "track {t}");
                let mut written: Vec<(u8, bool)> = tr.bytes.iter().map(|&b| (b, false)).collect();
                // Read back what is on it: every block, in its place.
                let mut copy = vec![0u8; 819_200];
                let n = store_written(f, &mut copy, t, side, &written, None);
                assert_eq!(n as usize, f.sectors(t));
                for s in 0..f.sectors(t) {
                    let at = f.offset(t, side, s);
                    assert_eq!(copy[at..at + 3], [t, side, s as u8]);
                }
                written.clear();
            }
        }
    }

    #[test]
    fn a_drive_answers_its_registers_and_takes_commands() {
        let mut d = FloppyDrive::new(true);
        assert!(!d.sense(0xE, 0), "installed");
        assert!(d.sense(0x1, 0), "no disk");
        assert!(d.sense(0xA, 0), "a SuperDrive");
        d.insert(DiskFormat::Mfm1440K, true);
        assert!(!d.sense(0x1, 0), "disk in place");
        assert!(!d.sense(0x3, 0), "write protected");
        assert!(!d.sense(0xF, 0), "high density");
        assert!(d.sense(0x6, 0), "switched");
        d.command(1, true);
        assert!(!d.sense(0x6, 0), "switched cleared");
        // Motor on, step in twice, out once.
        d.command(4, false);
        assert!(!d.sense(0x4, 0) && !d.sense(0xD, 0), "spinning and ready");
        assert!(!d.sense(0x5, 0), "track 0");
        d.command(0, false);
        d.command(2, false);
        d.command(2, false);
        d.command(0, true);
        d.command(2, false);
        assert_eq!(d.track, 1);
        assert!(d.sense(0x5, 0) && d.sense(0x0, 0));
        // MFM mode, then eject.
        d.command(3, false);
        assert!(d.sense(0xB, 0));
        d.command(6, true);
        assert!(d.ejected && d.disk.is_none() && d.sense(0x1, 0));
        // An 800K disk in an 800K drive is not high density.
        let mut e = FloppyDrive::new(false);
        e.insert(DiskFormat::Gcr800K, false);
        assert!(e.sense(0xF, 0) && !e.sense(0xA, 0) && e.sense(0x3, 0));
        // No drive: every register reads high.
        let none = FloppyDrive::default();
        assert!((0..16).all(|r| none.sense(r, 0)));
    }
}
